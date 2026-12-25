//! Platform-independent input events consumed by the spatial desktop router.
//!
//! These events describe user intent, not operating-system-specific event
//! structures. Platform adapters translate them to native input APIs.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SpatialInputEvent {
    /// Relative physical pointer movement in logical points.
    MouseDelta { dx: f64, dy: f64 },
    /// Button index: 0 = primary, 1 = secondary, 2 = auxiliary.
    MouseButton { button: u8, down: bool },
    /// Scroll deltas; continuous is true for high-resolution trackpad input.
    Scroll { delta_x: f64, delta_y: f64, continuous: bool },
    /// Request that the application leave Spatial Desktop mode.
    ExitSpatialMode,
}

#[cfg(test)]
mod tests {
    use super::SpatialInputEvent;

    #[test]
    fn normalized_events_are_copyable_and_comparable() {
        let event = SpatialInputEvent::MouseDelta { dx: 1.5, dy: -2.0 };
        assert_eq!(event, event);
        let scroll = SpatialInputEvent::Scroll {
            delta_x: 0.0, delta_y: 12.0, continuous: true,
        };
        assert_eq!(scroll, SpatialInputEvent::Scroll {
            delta_x: 0.0, delta_y: 12.0, continuous: true,
        });
    }
}
