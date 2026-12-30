//! Comparing secrets.

/// Constant-time-ish comparison; tokens are fixed-length hex.
pub fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_equal_text_is_the_same() {
        assert!(same("ab12", "ab12"));
        for other in ["ab13", "ab1", "ab122", ""] {
            assert!(!same("ab12", other));
        }
    }
}
