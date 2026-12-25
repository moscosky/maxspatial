//! Six-axis Mahony IMU orientation estimator.
//! Gyroscope input is radians/second; accelerometer input is m/s^2.

#[derive(Debug, Clone, Copy)]
pub struct Orientation {
    /// Quaternion [w, x, y, z], with yaw initially arbitrary.
    pub q: [f32; 4],
    pub roll: f32,
    pub pitch: f32,
    pub yaw: f32,
}

#[derive(Debug, Clone)]
pub struct MahonyImu {
    q: [f32; 4],
    kp: f32,
    ki: f32,
    integral: [f32; 3],
    initialized: bool,
}

impl Default for MahonyImu {
    fn default() -> Self { Self::new(1.5, 0.0) }
}

impl MahonyImu {
    pub fn new(kp: f32, ki: f32) -> Self {
        Self { q: [1.0, 0.0, 0.0, 0.0], kp, ki, integral: [0.0; 3], initialized: false }
    }

    /// Initialize tilt from gravity. Yaw is set to zero because gravity cannot determine heading.
    pub fn initialize_from_accel(&mut self, accel: [f32; 3]) -> bool {
        let n = norm(accel);
        if !n.is_finite() || n < 1.0 { return false; }
        let ax = accel[0] / n;
        let ay = accel[1] / n;
        let az = accel[2] / n;
        let roll = ay.atan2(az);
        let pitch = (-ax).atan2((ay * ay + az * az).sqrt());
        self.q = quat_from_euler(roll, pitch, 0.0);
        normalize_quat(&mut self.q);
        self.initialized = true;
        true
    }

    /// Update orientation. dt_seconds should come from the device timestamp.
    pub fn update(&mut self, gyro_rad_s: [f32; 3], accel_m_s2: [f32; 3], dt_seconds: f32) -> Orientation {
        if !self.initialized {
            self.initialize_from_accel(accel_m_s2);
        }
        if !dt_seconds.is_finite() || !(0.0001..=0.05).contains(&dt_seconds) {
            return self.orientation();
        }

        let mut gx = gyro_rad_s[0];
        let mut gy = gyro_rad_s[1];
        let mut gz = gyro_rad_s[2];
        let an = norm(accel_m_s2);

        // Accelerometer correction is trusted only near 1 g. During strong linear
        // acceleration its direction is not a reliable gravity reference.
        if an.is_finite() && an > 1.0 && (an - 9.80665).abs() < 2.5 {
            let ax = accel_m_s2[0] / an;
            let ay = accel_m_s2[1] / an;
            let az = accel_m_s2[2] / an;
            let [q0, q1, q2, q3] = self.q;

            // Estimated gravity direction in sensor coordinates.
            let vx = 2.0 * (q1 * q3 - q0 * q2);
            let vy = 2.0 * (q0 * q1 + q2 * q3);
            let vz = q0 * q0 - q1 * q1 - q2 * q2 + q3 * q3;

            // Cross product: measured gravity x estimated gravity.
            let error = [ay * vz - az * vy, az * vx - ax * vz, ax * vy - ay * vx];
            if self.ki > 0.0 {
                for i in 0..3 {
                    self.integral[i] += self.ki * error[i] * dt_seconds;
                }
                gx += self.integral[0]; gy += self.integral[1]; gz += self.integral[2];
            }
            gx += 2.0 * self.kp * error[0];
            gy += 2.0 * self.kp * error[1];
            gz += 2.0 * self.kp * error[2];
        }

        let [q0, q1, q2, q3] = self.q;
        let half_dt = 0.5 * dt_seconds;
        self.q[0] += (-q1 * gx - q2 * gy - q3 * gz) * half_dt;
        self.q[1] += ( q0 * gx + q2 * gz - q3 * gy) * half_dt;
        self.q[2] += ( q0 * gy - q1 * gz + q3 * gx) * half_dt;
        self.q[3] += ( q0 * gz + q1 * gy - q2 * gx) * half_dt;
        normalize_quat(&mut self.q);
        self.orientation()
    }

    pub fn orientation(&self) -> Orientation {
        let [w, x, y, z] = self.q;
        let sinr = 2.0 * (w * x + y * z);
        let cosr = 1.0 - 2.0 * (x * x + y * y);
        let sinp = (2.0 * (w * y - z * x)).clamp(-1.0, 1.0);
        let siny = 2.0 * (w * z + x * y);
        let cosy = 1.0 - 2.0 * (y * y + z * z);
        Orientation { q: self.q, roll: sinr.atan2(cosr), pitch: sinp.asin(), yaw: siny.atan2(cosy) }
    }
}

fn norm(v: [f32; 3]) -> f32 { (v[0]*v[0] + v[1]*v[1] + v[2]*v[2]).sqrt() }
fn normalize_quat(q: &mut [f32; 4]) {
    let n = (q[0]*q[0] + q[1]*q[1] + q[2]*q[2] + q[3]*q[3]).sqrt();
    if n.is_finite() && n > 1e-8 { for v in q { *v /= n; } }
}
fn quat_from_euler(roll: f32, pitch: f32, yaw: f32) -> [f32; 4] {
    let (sr, cr) = (0.5 * roll).sin_cos();
    let (sp, cp) = (0.5 * pitch).sin_cos();
    let (sy, cy) = (0.5 * yaw).sin_cos();
    [cr*cp*cy + sr*sp*sy, sr*cp*cy - cr*sp*sy, cr*sp*cy + sr*cp*sy, cr*cp*sy - sr*sp*cy]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gravity_initialization_produces_finite_tilt_and_zero_yaw() {
        let mut f = MahonyImu::default();
        assert!(f.initialize_from_accel([0.0, 8.4, 5.1]));
        let o = f.orientation();
        assert!(o.roll.is_finite() && o.pitch.is_finite() && o.yaw.abs() < 1e-5);
        let qn = o.q.iter().map(|x| x*x).sum::<f32>().sqrt();
        assert!((qn - 1.0).abs() < 1e-5);
    }
    #[test]
    fn constant_rate_yaw_integrates() {
        let mut f = MahonyImu::new(0.0, 0.0);
        f.initialize_from_accel([0.0, 0.0, 9.80665]);
        let mut o = f.orientation();
        for _ in 0..500 { o = f.update([0.0, 0.0, 1.0], [0.0, 0.0, 9.80665], 0.002); }
        assert!((o.yaw - 1.0).abs() < 0.02, "yaw={}", o.yaw);
    }
}
