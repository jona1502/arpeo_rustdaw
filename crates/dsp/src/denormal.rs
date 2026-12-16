//! Denormale Zahlen im Audio Thread abschalten (flush to zero, denormals are zero).

/// Schaltet auf dem aufrufenden Thread Denormale ab.
///
/// Wirkt nur auf den Thread, der die Funktion aufruft. Der Audio Callback
/// ruft sie deshalb einmal selbst auf, nicht der Thread, der den Stream baut.
///
/// Auf x86_64 setzen wir die Bits FTZ (0x8000) und DAZ (0x0040) im MXCSR,
/// auf aarch64 das Bit FZ (Bit 24) im FPCR. Auf anderen Architekturen
/// passiert nichts, dort bleibt [`crate::sanitize::flush_denormal`] als Netz.
/// Die Funktion allokiert nicht, sperrt nicht und gibt nichts aus.
pub fn enable_ftz_daz() {
    imp::enable();
}

#[cfg(target_arch = "x86_64")]
mod imp {
    use core::arch::asm;

    const FTZ: u32 = 1 << 15;
    const DAZ: u32 = 1 << 6;

    pub fn enable() {
        let mut csr: u32 = 0;
        // SAFETY: stmxcsr schreibt genau 4 Byte an die Adresse von `csr`, die
        // gueltig und beschreibbar ist. SSE gehoert zu x86_64.
        unsafe {
            asm!("stmxcsr [{p}]", p = in(reg) &mut csr, options(nostack, preserves_flags));
        }
        csr |= FTZ | DAZ;
        // SAFETY: ldmxcsr liest 4 Byte von `csr`. Gesetzt werden nur die
        // Bits FTZ und DAZ auf dem zuvor gelesenen Wert, also kein
        // reservierter Wert, der einen Fehler ausloest.
        unsafe {
            asm!("ldmxcsr [{p}]", p = in(reg) &csr, options(nostack, readonly, preserves_flags));
        }
    }
}

#[cfg(target_arch = "aarch64")]
mod imp {
    use core::arch::asm;

    const FZ: u64 = 1 << 24;

    pub fn enable() {
        let fpcr: u64;
        // SAFETY: Lesen von FPCR hat keine Nebenwirkung und ist im
        // Benutzermodus erlaubt.
        unsafe {
            asm!("mrs {r}, fpcr", r = out(reg) fpcr, options(nomem, nostack, preserves_flags));
        }
        let fpcr = fpcr | FZ;
        // SAFETY: Schreibt den gelesenen FPCR Wert mit gesetztem FZ Bit
        // zurueck. Das aendert nur die Behandlung Denormaler im aktuellen Thread.
        unsafe {
            asm!("msr fpcr, {r}", r = in(reg) fpcr, options(nomem, nostack, preserves_flags));
        }
    }
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
mod imp {
    pub fn enable() {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hint::black_box;

    /// Fuehrt `f` auf einem frischen Thread aus, damit der Zustand der FPU
    /// keinen anderen Test beeinflusst.
    fn on_fresh_thread(f: fn()) {
        std::thread::spawn(f).join().unwrap();
    }

    #[cfg(target_arch = "x86_64")]
    fn mxcsr() -> u32 {
        let mut csr: u32 = 0;
        // SAFETY: stmxcsr schreibt genau 4 Byte in `csr`, SSE gehoert zu x86_64.
        unsafe {
            core::arch::asm!("stmxcsr [{p}]", p = in(reg) &mut csr, options(nostack, preserves_flags));
        }
        csr
    }

    #[test]
    #[cfg(target_arch = "x86_64")]
    fn x86_64_sets_ftz_and_daz_bits() {
        on_fresh_thread(|| {
            assert_eq!(mxcsr() & 0x8040, 0);
            enable_ftz_daz();
            assert_eq!(mxcsr() & 0x8040, 0x8040);
        });
    }

    #[test]
    #[cfg(target_arch = "x86_64")]
    fn x86_64_denormal_results_and_inputs_become_zero() {
        on_fresh_thread(|| {
            // Ohne Schalter bleibt das Ergebnis denormal.
            let before = black_box(f32::MIN_POSITIVE) * black_box(0.5);
            assert!(before.is_subnormal());
            enable_ftz_daz();
            // FTZ: ein denormales Ergebnis wird 0.
            let after = black_box(f32::MIN_POSITIVE) * black_box(0.5);
            assert_eq!(after, 0.0);
            // DAZ: ein denormaler Eingang zaehlt als 0.
            let tiny = black_box(f32::from_bits(1));
            assert_eq!(tiny * black_box(1e30), 0.0);
        });
    }

    #[test]
    fn calling_twice_and_on_any_arch_does_not_panic() {
        on_fresh_thread(|| {
            enable_ftz_daz();
            enable_ftz_daz();
            // Normale Zahlen bleiben davon unberuehrt.
            assert_eq!(black_box(1.5f32) * black_box(2.0), 3.0);
        });
    }
}
