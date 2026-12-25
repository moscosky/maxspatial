//! Platform-independent Rokid Max 2 sensor and spatial math core.

pub mod ahrs;
pub mod input;
pub mod protocol;
pub mod quaternion;
pub mod scene;

pub use protocol::{
    decode_imu_report, norm, ImuSample, ACCEL_OFFSETS, GYRO_OFFSETS, MAG_OFFSETS,
    REPORT_ID_IMU, REPORT_LEN,
};
pub use quaternion::{
    camera_render_quaternion, euler, q_conj, q_mul, q_norm, q_rotate, q_slerp,
    sensor_to_head_relative_quaternion, q_from_euler_degrees, q_from_yaw_degrees,
};
pub use scene::{AnchorMode, SceneGraph, SceneLine, ScreenEntity, ScreenHit, Transform, MAX_SCREEN_ENTITIES};

pub use input::SpatialInputEvent;
