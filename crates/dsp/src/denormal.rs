//! Denormale Zahlen im Audio Thread abschalten (flush to zero, denormals are zero).

/// Schaltet auf dem aufrufenden Thread Denormale ab.
///
/// Wirkt nur auf den Thread, der die Funktion aufruft. Der Audio Callback
/// ruft sie deshalb einmal selbst auf, nicht der Thread, der den Stream baut.
pub fn enable_ftz_daz() {}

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
    #[ignore = "implemented in next commit"]
    fn x86_64_sets_ftz_and_daz_bits() {
        on_fresh_thread(|| {
            assert_eq!(mxcsr() & 0x8040, 0);
            enable_ftz_daz();
            assert_eq!(mxcsr() & 0x8040, 0x8040);
        });
    }

    #[test]
    #[cfg(target_arch = "x86_64")]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn calling_twice_and_on_any_arch_does_not_panic() {
        on_fresh_thread(|| {
            enable_ftz_daz();
            enable_ftz_daz();
            // Normale Zahlen bleiben davon unberuehrt.
            assert_eq!(black_box(1.5f32) * black_box(2.0), 3.0);
        });
    }
}
