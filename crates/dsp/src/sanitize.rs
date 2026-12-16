//! Absicherung von Ausgaengen gegen NaN, unendliche und denormale Werte.

/// Setzt winzige (denormale) Werte auf 0, damit die FPU nicht ausbremst.
pub fn flush_denormal(_x: f32) -> f32 {
    todo!("implemented in next commit")
}

/// Macht aus NaN und +-inf eine 0 und flusht denormale Werte.
pub fn sanitize(_x: f32) -> f32 {
    todo!("implemented in next commit")
}

/// Wendet [`sanitize`] auf einen ganzen Puffer an.
pub fn sanitize_slice(_buf: &mut [f32]) {
    todo!("implemented in next commit")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "implemented in next commit"]
    fn non_finite_becomes_zero() {
        assert_eq!(sanitize(f32::NAN), 0.0);
        assert_eq!(sanitize(f32::INFINITY), 0.0);
        assert_eq!(sanitize(f32::NEG_INFINITY), 0.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn normal_values_pass_unchanged() {
        for x in [0.0, 1.0, -1.0, 0.5, 1e-10, -3.25e5] {
            assert_eq!(sanitize(x), x);
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn denormals_are_flushed() {
        let tiny = f32::MIN_POSITIVE / 4.0;
        assert!(tiny != 0.0 && tiny.is_subnormal());
        assert_eq!(flush_denormal(tiny), 0.0);
        assert_eq!(flush_denormal(-tiny), 0.0);
        assert_eq!(sanitize(tiny), 0.0);
        assert_eq!(flush_denormal(1e-20), 1e-20);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn slice_is_sanitized() {
        let mut buf = [1.0, f32::NAN, f32::INFINITY, -2.0];
        sanitize_slice(&mut buf);
        assert_eq!(buf, [1.0, 0.0, 0.0, -2.0]);
    }
}
