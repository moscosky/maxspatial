//! Quaternion operations and empirically validated Rokid coordinate transforms.
//! Quaternion order is [w, x, y, z].

pub fn q_conj(q: [f32; 4]) -> [f32; 4] {
    [q[0], -q[1], -q[2], -q[3]]
}

pub fn q_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0]*b[0] - a[1]*b[1] - a[2]*b[2] - a[3]*b[3],
        a[0]*b[1] + a[1]*b[0] + a[2]*b[3] - a[3]*b[2],
        a[0]*b[2] - a[1]*b[3] + a[2]*b[0] + a[3]*b[1],
        a[0]*b[3] + a[1]*b[2] - a[2]*b[1] + a[3]*b[0],
    ]
}

pub fn q_norm(mut q: [f32; 4]) -> [f32; 4] {
    let n = q.iter().map(|x| x*x).sum::<f32>().sqrt();
    if n.is_finite() && n > 1.0e-8 {
        for x in &mut q { *x /= n; }
    }
    q
}


/// Spherical interpolation between unit quaternions.
/// `t` is clamped to [0, 1]; the shortest rotational path is always used.
pub fn q_slerp(a: [f32; 4], mut b: [f32; 4], t: f32) -> [f32; 4] {
    let t = t.clamp(0.0, 1.0);
    let a = q_norm(a);
    b = q_norm(b);
    let mut dot = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum::<f32>();

    // q and -q represent the same orientation. Flip B to avoid the long arc.
    if dot < 0.0 {
        dot = -dot;
        for value in &mut b { *value = -*value; }
    }

    if dot > 0.9995 {
        let mut out = [0.0; 4];
        for i in 0..4 { out[i] = a[i] + t * (b[i] - a[i]); }
        return q_norm(out);
    }

    let theta = dot.clamp(-1.0, 1.0).acos();
    let sin_theta = theta.sin();
    if sin_theta.abs() < 1.0e-6 { return a; }
    let wa = ((1.0 - t) * theta).sin() / sin_theta;
    let wb = (t * theta).sin() / sin_theta;
    q_norm([
        wa*a[0] + wb*b[0],
        wa*a[1] + wb*b[1],
        wa*a[2] + wb*b[2],
        wa*a[3] + wb*b[3],
    ])
}

pub fn q_rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let p = [0.0, v[0], v[1], v[2]];
    let r = q_mul(q_mul(q, p), q_conj(q));
    [r[1], r[2], r[3]]
}

/// Euler angles in degrees, returned as [roll, pitch, yaw].
pub fn euler(q: [f32; 4]) -> [f32; 3] {
    let [w, x, y, z] = q;
    let roll = (2.0*(w*x + y*z)).atan2(1.0 - 2.0*(x*x + y*y));
    let pitch = (2.0*(w*y - z*x)).clamp(-1.0, 1.0).asin();
    let yaw = (2.0*(w*z + x*y)).atan2(1.0 - 2.0*(y*y + z*z));
    [roll.to_degrees(), pitch.to_degrees(), yaw.to_degrees()]
}


/// Construct a normalized quaternion from roll, pitch and yaw in degrees.
/// Uses the same X/Y/Z Euler convention as `euler()`.
/// Construct a yaw rotation around the world's +Y (up) axis.
/// This is the correct heading axis for the scene graph's +Y-up coordinates.
pub fn q_from_yaw_degrees(yaw_deg: f32) -> [f32; 4] {
    let half = 0.5 * yaw_deg.to_radians();
    [half.cos(), 0.0, half.sin(), 0.0]
}

pub fn q_from_euler_degrees(roll_deg: f32, pitch_deg: f32, yaw_deg: f32) -> [f32; 4] {
    let (roll, pitch, yaw) = (roll_deg.to_radians(), pitch_deg.to_radians(), yaw_deg.to_radians());
    let (sr, cr) = (0.5 * roll).sin_cos();
    let (sp, cp) = (0.5 * pitch).sin_cos();
    let (sy, cy) = (0.5 * yaw).sin_cos();
    q_norm([
        cr*cp*cy + sr*sp*sy,
        sr*cp*cy - cr*sp*sy,
        cr*sp*cy + sr*cp*sy,
        cr*cp*sy - sr*sp*cy,
    ])
}

/// Convert a relative rotation from the native sensor frame to the semantic
/// head-angle frame. This is the v0.8.7 empirically validated transform.
pub fn sensor_to_head_relative_quaternion(q: [f32; 4]) -> [f32; 4] {
    const C: [f32; 4] = [0.5, 0.5, 0.5, 0.5];
    let c_inv = q_conj(C);
    q_norm(q_mul(q_mul(C, q), c_inv))
}

/// v0.8.7 camera transform: keep camera X/Y behaviour and reverse only the
/// camera Z (in-plane roll) Euler component. Do not "simplify" this to a
/// generic inverse; the tested screen behaviour depends on this convention.
pub fn camera_render_quaternion(q_sensor: [f32; 4]) -> [f32; 4] {
    let a = euler(q_sensor);
    let (roll, pitch, yaw) = (
        a[0].to_radians(),
        a[1].to_radians(),
        -a[2].to_radians(),
    );
    let (sr, cr) = (0.5*roll).sin_cos();
    let (sp, cp) = (0.5*pitch).sin_cos();
    let (sy, cy) = (0.5*yaw).sin_cos();
    q_norm([
        cr*cp*cy + sr*sp*sy,
        sr*cp*cy - cr*sp*sy,
        cr*sp*cy + sr*cp*sy,
        cr*cp*sy - sr*sp*cy,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis_angle(axis: [f32; 3], angle: f32) -> [f32; 4] {
        let h = angle * 0.5;
        let s = h.sin();
        [h.cos(), axis[0]*s, axis[1]*s, axis[2]*s]
    }

    #[test]
    fn semantic_head_axes_match_measured_sensor_axes() {
        let angle = 0.7;
        let cases = [
            ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
            ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        ];
        for (sensor_axis, expected_head_axis) in cases {
            let got = sensor_to_head_relative_quaternion(axis_angle(sensor_axis, angle));
            let expected = axis_angle(expected_head_axis, angle);
            let dot = (0..4).map(|i| got[i] * expected[i]).sum::<f32>().abs();
            assert!(dot > 0.9999, "got {:?}, expected {:?}", got, expected);
        }
    }

    #[test]
    fn camera_roll_correction_preserves_other_components() {
        let input = axis_angle([0.0, 0.0, 1.0], 0.4);
        let output = camera_render_quaternion(input);
        let expected = axis_angle([0.0, 0.0, 1.0], -0.4);
        let dot = (0..4).map(|i| output[i] * expected[i]).sum::<f32>().abs();
        assert!(dot > 0.9999);
    }

    #[test]
    fn camera_transform_preserves_validated_yaw_and_pitch_axes() {
        let angle = 0.35;
        for axis in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
            let input = axis_angle(axis, angle);
            let output = camera_render_quaternion(input);
            let dot = (0..4).map(|i| input[i] * output[i]).sum::<f32>().abs();
            assert!(dot > 0.9999, "camera transform changed X/Y rotation: {:?}", output);
        }
    }

    #[test]
    fn world_yaw_rotates_screen_front_toward_positive_x() {
        let q = q_from_yaw_degrees(45.0);
        let front = q_rotate(q, [0.0, 0.0, -1.0]);
        assert!(front[0] < -0.7, "expected front normal to point toward -X, got {:?}", front);
        assert!(front[1].abs() < 1e-5);
        assert!(front[2] < -0.7);
    }


    #[test]
    fn slerp_uses_shortest_path_and_preserves_unit_norm() {
        let a = [1.0, 0.0, 0.0, 0.0];
        let b = [-0.70710677, 0.0, -0.70710677, 0.0];
        let mid = q_slerp(a, b, 0.5);
        let norm = mid.iter().map(|x| x*x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1.0e-5);
        assert!(mid[0] > 0.0, "interpolation should choose the short equivalent quaternion");
    }

    #[test]
    fn quaternion_rotation_preserves_vector_length() {
        let q = axis_angle([0.0, 1.0, 0.0], 1.1);
        let v = [1.0, 2.0, 3.0];
        let r = q_rotate(q, v);
        let n0 = v.iter().map(|x| x*x).sum::<f32>().sqrt();
        let n1 = r.iter().map(|x| x*x).sum::<f32>().sqrt();
        assert!((n0-n1).abs() < 1e-5);
    }
}
