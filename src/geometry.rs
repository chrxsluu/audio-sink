pub fn fitted_outer_height(outer: i32, client: i32, content: i32) -> Option<i32> {
    (client != content).then_some(outer + content - client)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_resize_when_client_already_fits() {
        assert_eq!(fitted_outer_height(420, 420, 420), None);
        assert_eq!(fitted_outer_height(434, 420, 420), None);
    }

    #[test]
    fn resize_keeps_the_frame_border() {
        assert_eq!(fitted_outer_height(434, 420, 380), Some(394));
        assert_eq!(fitted_outer_height(420, 420, 500), Some(500));
    }

    #[test]
    fn repeated_fits_converge() {
        let border = 14;
        let mut outer = 434;
        for _ in 0..3 {
            if let Some(next) = fitted_outer_height(outer, outer - border, 380) {
                outer = next;
            }
        }
        assert_eq!(fitted_outer_height(outer, outer - border, 380), None);
    }
}
