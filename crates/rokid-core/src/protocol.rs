//! Rokid Max 2 HID report decoding. Offsets remain empirically inferred.
//! Sensor float fields are little-endian IEEE-754 f32 values.

pub const REPORT_ID_IMU: u8 = 0x11;
pub const REPORT_LEN: usize = 64;
pub const ACCEL_OFFSETS: [usize; 3] = [9, 13, 17];
pub const GYRO_OFFSETS: [usize; 3] = [21, 25, 29];
pub const MAG_OFFSETS: [usize; 3] = [33, 37, 41];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImuSample {
    pub report_id: u8,
    pub device_timestamp_ticks: u64,
    pub flags: u8,
    pub accel: [f32; 3],
    pub gyro: [f32; 3],
    pub mag: [f32; 3],
}

impl ImuSample {
    pub fn accel_norm(&self) -> f32 { norm(self.accel) }
    pub fn gyro_norm(&self) -> f32 { norm(self.gyro) }
    pub fn mag_norm(&self) -> f32 { norm(self.mag) }
}

pub fn norm(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn read_f32(report: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes([
        report[offset], report[offset + 1], report[offset + 2], report[offset + 3],
    ])
}

/// Decode report 0x11. Returns None for other report IDs or unexpected sizes.
pub fn decode_imu_report(report: &[u8]) -> Option<ImuSample> {
    if report.len() != REPORT_LEN || report[0] != REPORT_ID_IMU {
        return None;
    }

    let mut timestamp_bytes = [0u8; 8];
    timestamp_bytes[..7].copy_from_slice(&report[1..8]);
    let device_timestamp_ticks = u64::from_le_bytes(timestamp_bytes);

    let sample = ImuSample {
        report_id: report[0],
        device_timestamp_ticks,
        flags: report[8],
        accel: ACCEL_OFFSETS.map(|o| read_f32(report, o)),
        gyro: GYRO_OFFSETS.map(|o| read_f32(report, o)),
        mag: MAG_OFFSETS.map(|o| read_f32(report, o)),
    };

    let all_finite = sample.accel.into_iter()
        .chain(sample.gyro)
        .chain(sample.mag)
        .all(f32::is_finite);
    all_finite.then_some(sample)
}


#[cfg(test)]
mod tests {
    use super::*;

    fn sample_report() -> Vec<u8> {
        let hex = "1151c3d07e6500000008234e3d393119411ff4134010678b3a3009093a80be1ab99a991fc29a9907429a99c34100010003d6a77e65000000000000503c000000";
        (0..hex.len()).step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn decodes_timestamp_and_sensor_vectors() {
        let bytes = sample_report();
        assert_eq!(bytes.len(), REPORT_LEN);
        let s = decode_imu_report(&bytes).unwrap();
        assert_eq!(s.report_id, 0x11);
        assert_eq!(s.device_timestamp_ticks, 0x0000_0065_7ed0_c351);
        assert_eq!(s.flags, 0);
        assert!((s.accel[0] - 0.0508).abs() < 0.001);
        assert!((s.accel[1] - 9.575).abs() < 0.01);
        assert!((s.accel[2] - 2.311).abs() < 0.01);
        assert!(s.accel_norm() > 9.7 && s.accel_norm() < 10.0);
        assert!(s.gyro_norm() < 0.01);
        assert!(s.mag_norm() > 56.0 && s.mag_norm() < 59.0);
    }

    #[test]
    fn rejects_other_ids_and_wrong_lengths() {
        let mut bytes = sample_report();
        bytes[0] = 0x02;
        assert!(decode_imu_report(&bytes).is_none());
        let bytes = sample_report();
        assert!(decode_imu_report(&bytes[..63]).is_none());
    }
}
