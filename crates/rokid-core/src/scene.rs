//! Small platform-independent spatial scene graph for virtual screens.
//!
//! Coordinates use +X right, +Y up, +Z forward from the initial viewer pose.
//! The camera quaternion passed to `render_lines` maps world coordinates into
//! the current camera view, matching the validated v0.12.2 renderer contract.

use crate::quaternion::{q_conj, q_mul, q_norm, q_rotate, q_from_yaw_degrees};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorMode {
    /// Screen remains at a fixed pose in the virtual world as the head rotates.
    WorldLocked,
    /// Screen remains at a fixed pose relative to the viewer's current head pose.
    HeadLocked,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub position: [f32; 3],
    /// Quaternion in [w, x, y, z] order.
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            position: [0.0, 0.0, 3.5],
            rotation: [1.0, 0.0, 0.0, 0.0],
            scale: [1.0; 3],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScreenEntity {
    pub id: u64,
    pub name: String,
    pub transform: Transform,
    pub width: f32,
    pub height: f32,
    pub anchor: AnchorMode,
    pub visible: bool,
    /// When true, pointer interaction cannot move, resize, or rotate this screen.
    pub interaction_locked: bool,
    pub color: [u8; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneLine {
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub color: [u8; 3],
}

pub const MAX_SCREEN_ENTITIES: usize = 32;


#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenHit {
    pub screen_id: u64,
    /// Normalized screen coordinates: (0,0) bottom-left, (1,1) top-right.
    pub uv: [f32; 2],
    pub distance: f32,
}

#[derive(Clone, Debug)]
pub struct SceneGraph {
    screens: Vec<ScreenEntity>,
    next_id: u64,
}

impl Default for SceneGraph {
    fn default() -> Self {
        Self {
            screens: vec![ScreenEntity {
                id: 1,
                name: "Main screen".into(),
                transform: Transform::default(),
                width: 4.2,
                height: 2.36,
                anchor: AnchorMode::WorldLocked,
                visible: true,
                interaction_locked: false,
                color: [117, 184, 255],
            }],
            next_id: 2,
        }
    }
}

impl SceneGraph {
    pub fn screens(&self) -> &[ScreenEntity] { &self.screens }
    pub fn screen(&self, id: u64) -> Option<&ScreenEntity> {
        self.screens.iter().find(|screen| screen.id == id)
    }
    pub fn screen_mut(&mut self, id: u64) -> Option<&mut ScreenEntity> {
        self.screens.iter_mut().find(|screen| screen.id == id)
    }

    pub fn add_screen(&mut self) -> u64 {
        if self.screens.len() >= MAX_SCREEN_ENTITIES {
            return self.screens.last().map(|screen| screen.id).unwrap_or(1);
        }
        let id = self.next_id;
        self.next_id += 1;
        let index = self.screens.len();
        let colors = [[112, 221, 168], [255, 190, 105], [190, 150, 255], [255, 130, 160]];
        // Build a shallow, progressive inward curve. Added screens alternate
        // right/left; the first pair turns 15 degrees, the next pair 30, etc.
        // Position each new screen from the previous screen's outer edge and
        // the new screen's inner edge, so the two 3D edges meet exactly.
        let side = if index % 2 == 1 { 1.0_f32 } else { -1.0_f32 };
        let row = (index + 1) / 2;
        let angle = (row as f32 * 15.0).min(75.0);
        let previous_index = if row == 1 { 0 } else { index - 2 };
        let previous = &self.screens[previous_index];
        let previous_position = previous.transform.position;
        let previous_rotation = q_norm(previous.transform.rotation);
        let previous_width = previous.width;
        let width = 4.2_f32;
        let rotation = q_from_yaw_degrees(side * angle);

        // Find the shared edge in world space, then place the new screen so
        // its inner edge lands on that exact same line. Deriving this from the
        // actual quaternions avoids sign/convention mistakes in hand-written
        // trigonometric offsets and also respects a manually rotated neighbor.
        let previous_outer_edge = q_rotate(
            previous_rotation,
            [side * previous_width * 0.5, 0.0, 0.0],
        );
        let new_inner_edge = q_rotate(
            rotation,
            [-side * width * 0.5, 0.0, 0.0],
        );
        let position = [
            previous_position[0] + previous_outer_edge[0] - new_inner_edge[0],
            previous_position[1] + previous_outer_edge[1] - new_inner_edge[1],
            previous_position[2] + previous_outer_edge[2] - new_inner_edge[2],
        ];
        self.screens.push(ScreenEntity {
            id,
            name: format!("Screen {index}"),
            transform: Transform {
                position,
                // In this renderer's effective screen-facing convention,
                // positive yaw is required on the right to turn its normal
                // inward toward the viewer; mirror the sign on the left.
                rotation,
                ..Transform::default()
            },
            width,
            height: 2.36,
            anchor: AnchorMode::WorldLocked,
            visible: true,
            interaction_locked: false,
            color: colors[(index - 1) % colors.len()],
        });
        id
    }

    pub fn remove_screen(&mut self, id: u64) -> bool {
        if self.screens.len() <= 1 { return false; }
        if let Some(index) = self.screens.iter().position(|screen| screen.id == id) {
            self.screens.remove(index);
            true
        } else {
            false
        }
    }


    /// Intersect a world-space ray with visible screen planes and return the
    /// nearest hit. `origin` and `direction` must use the scene's world frame.
    pub fn hit_test_ray(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        view_q: [f32; 4],
    ) -> Option<ScreenHit> {
        fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
            a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
        }
        fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
            [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
        }
        fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
            [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ]
        }

        let mut nearest: Option<ScreenHit> = None;
        for screen in self.screens.iter().filter(|screen| screen.visible) {
            let Some(quad) = self.screen_quad(screen.id, view_q) else { continue; };
            let right = sub(quad[1], quad[0]);
            let up = sub(quad[3], quad[0]);
            let normal = cross(right, up);
            let denominator = dot(direction, normal);
            if denominator.abs() < 1.0e-6 { continue; }
            let distance = dot(sub(quad[0], origin), normal) / denominator;
            if distance <= 0.0 { continue; }
            if nearest.is_some_and(|hit| distance >= hit.distance) { continue; }

            let point = [
                origin[0] + direction[0] * distance,
                origin[1] + direction[1] * distance,
                origin[2] + direction[2] * distance,
            ];
            let relative = sub(point, quad[0]);
            let right_len2 = dot(right, right);
            let up_len2 = dot(up, up);
            if right_len2 < 1.0e-8 || up_len2 < 1.0e-8 { continue; }
            let u = dot(relative, right) / right_len2;
            let v = dot(relative, up) / up_len2;
            if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                continue;
            }
            nearest = Some(ScreenHit {
                screen_id: screen.id,
                uv: [u, v],
                distance,
            });
        }
        nearest
    }

    /// Intersect a ray with one visible screen plane and return its UV even
    /// when the point lies outside the screen rectangle. Useful for interaction
    /// tools that intentionally keep a gesture constrained to one screen.
    pub fn hit_test_screen_ray(
        &self,
        screen_id: u64,
        origin: [f32; 3],
        direction: [f32; 3],
        view_q: [f32; 4],
    ) -> Option<ScreenHit> {
        let quad = self.screen_quad(screen_id, view_q)?;
        let dot = |a: [f32; 3], b: [f32; 3]| a[0]*b[0] + a[1]*b[1] + a[2]*b[2];
        let sub = |a: [f32; 3], b: [f32; 3]| [a[0]-b[0], a[1]-b[1], a[2]-b[2]];
        let cross = |a: [f32; 3], b: [f32; 3]| [
            a[1]*b[2]-a[2]*b[1], a[2]*b[0]-a[0]*b[2], a[0]*b[1]-a[1]*b[0]
        ];
        let right = sub(quad[1], quad[0]);
        let up = sub(quad[3], quad[0]);
        let normal = cross(right, up);
        let denominator = dot(direction, normal);
        if denominator.abs() < 1.0e-6 { return None; }
        let distance = dot(sub(quad[0], origin), normal) / denominator;
        if distance <= 0.0 { return None; }
        let point = [
            origin[0] + direction[0]*distance,
            origin[1] + direction[1]*distance,
            origin[2] + direction[2]*distance,
        ];
        let relative = sub(point, quad[0]);
        let right_len2 = dot(right, right);
        let up_len2 = dot(up, up);
        if right_len2 < 1.0e-8 || up_len2 < 1.0e-8 { return None; }
        Some(ScreenHit {
            screen_id,
            uv: [dot(relative, right)/right_len2, dot(relative, up)/up_len2],
            distance,
        })
    }

    /// Return the selected screen's four world-space corners in
    /// bottom-left, bottom-right, top-right, top-left order. This is used by
    /// the textured desktop surface; the GPU applies the camera quaternion.
    pub fn screen_quad(&self, id: u64, view_q: [f32; 4]) -> Option<[[f32; 3]; 4]> {
        let screen = self.screen(id)?;
        if !screen.visible { return None; }
        let inverse_view = q_conj(q_norm(view_q));
        let (position, rotation) = match screen.anchor {
            AnchorMode::WorldLocked => (screen.transform.position, q_norm(screen.transform.rotation)),
            AnchorMode::HeadLocked => (
                q_rotate(inverse_view, screen.transform.position),
                q_norm(q_mul(inverse_view, screen.transform.rotation)),
            ),
        };
        let half_w = screen.width * 0.5;
        let half_h = screen.height * 0.5;
        let corners = [
            [-half_w, -half_h, 0.0],
            [ half_w, -half_h, 0.0],
            [ half_w,  half_h, 0.0],
            [-half_w,  half_h, 0.0],
        ];
        Some(corners.map(|p| {
            let scaled = [
                p[0] * screen.transform.scale[0],
                p[1] * screen.transform.scale[1],
                p[2] * screen.transform.scale[2],
            ];
            let rotated = q_rotate(rotation, scaled);
            [rotated[0] + position[0], rotated[1] + position[1], rotated[2] + position[2]]
        }))
    }

    /// Produce world-space line geometry for every visible screen. The GPU
    /// renderer subsequently applies `view_q` exactly once in its vertex shader.
    pub fn render_lines(&self, view_q: [f32; 4]) -> Vec<SceneLine> {
        let mut lines = Vec::with_capacity(self.screens.len() * 40);
        let inverse_view = q_conj(q_norm(view_q));
        for screen in self.screens.iter().filter(|screen| screen.visible) {
            let (position, rotation) = match screen.anchor {
                AnchorMode::WorldLocked => (screen.transform.position, q_norm(screen.transform.rotation)),
                AnchorMode::HeadLocked => (
                    q_rotate(inverse_view, screen.transform.position),
                    q_norm(q_mul(inverse_view, screen.transform.rotation)),
                ),
            };
            let half_w = screen.width * 0.5;
            let half_h = screen.height * 0.5;
            let corners = [
                [-half_w, -half_h, 0.0],
                [ half_w, -half_h, 0.0],
                [ half_w,  half_h, 0.0],
                [-half_w,  half_h, 0.0],
            ];
            let world = |p: [f32; 3]| -> [f32; 3] {
                let scaled = [
                    p[0] * screen.transform.scale[0],
                    p[1] * screen.transform.scale[1],
                    p[2] * screen.transform.scale[2],
                ];
                let rotated = q_rotate(rotation, scaled);
                [rotated[0] + position[0], rotated[1] + position[1], rotated[2] + position[2]]
            };
            let mut add = |a: [f32; 3], b: [f32; 3], color: [u8; 3]| {
                lines.push(SceneLine { start: world(a), end: world(b), color });
            };
            for i in 0..4 { add(corners[i], corners[(i + 1) % 4], screen.color); }

            let inset = 0.10_f32.min(half_w * 0.2).min(half_h * 0.2);
            let inner = [
                [-half_w + inset, -half_h + inset, 0.0],
                [ half_w - inset, -half_h + inset, 0.0],
                [ half_w - inset,  half_h - inset, 0.0],
                [-half_w + inset,  half_h - inset, 0.0],
            ];
            let inner_color = [41, 73, 109];
            for i in 0..4 { add(inner[i], inner[(i + 1) % 4], inner_color); }
            let grid_color = [23, 43, 64];
            for i in -4..=4 {
                let x = half_w * i as f32 / 4.0;
                add([x, -half_h, 0.0], [x, half_h, 0.0], grid_color);
            }
            for i in -2..=2 {
                let y = half_h * i as f32 / 2.0;
                add([-half_w, y, 0.0], [half_w, y, 0.0], grid_color);
            }
            let axis = [76, 120, 159];
            add([-0.22, 0.0, 0.01], [0.22, 0.0, 0.01], axis);
            add([0.0, -0.22, 0.01], [0.0, 0.22, 0.01], axis);
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yaw(angle: f32) -> [f32; 4] {
        let h = angle * 0.5;
        [h.cos(), 0.0, h.sin(), 0.0]
    }

    #[test]
    fn default_scene_contains_one_world_locked_screen() {
        let scene = SceneGraph::default();
        assert_eq!(scene.screens().len(), 1);
        assert_eq!(scene.screens()[0].anchor, AnchorMode::WorldLocked);
        assert_eq!(scene.render_lines([1.0, 0.0, 0.0, 0.0]).len(), 24);
    }

    #[test]
    fn head_locked_screen_cancels_camera_rotation() {
        let mut scene = SceneGraph::default();
        scene.screens[0].anchor = AnchorMode::HeadLocked;
        let view = yaw(0.7);
        let lines = scene.render_lines(view);
        // Transform a point into world and back into camera space. It should
        // equal the same head-relative point, independent of head yaw.
        let world_point = lines[0].start;
        let camera_point = q_rotate(view, world_point);
        let expected = q_rotate([1.0, 0.0, 0.0, 0.0], [
            -2.1, -1.18, 3.5,
        ]);
        for i in 0..3 { assert!((camera_point[i] - expected[i]).abs() < 1e-4); }
    }

    #[test]
    fn world_locked_screen_does_not_move_when_camera_rotates() {
        let scene = SceneGraph::default();
        let identity = scene.render_lines([1.0, 0.0, 0.0, 0.0]);
        let rotated = scene.render_lines(yaw(0.7));
        assert_eq!(identity[0].start, rotated[0].start);
    }

    fn assert_points_close(a: [f32; 3], b: [f32; 3]) {
        for axis in 0..3 {
            assert!((a[axis] - b[axis]).abs() < 1e-4,
                "points differ on axis {axis}: {a:?} vs {b:?}");
        }
    }

    #[test]
    fn added_screens_form_progressive_inward_curve_with_touching_edges() {
        let mut scene = SceneGraph::default();
        let identity = [1.0, 0.0, 0.0, 0.0];
        let main = scene.screen_quad(1, identity).unwrap();

        let second_id = scene.add_screen(); // right, 15 degrees inward
        let second = scene.screen_quad(second_id, identity).unwrap();
        let third_id = scene.add_screen(); // left, 15 degrees inward
        let third = scene.screen_quad(third_id, identity).unwrap();
        let fourth_id = scene.add_screen(); // right, 30 degrees inward
        let fourth = scene.screen_quad(fourth_id, identity).unwrap();
        let fifth_id = scene.add_screen(); // left, 30 degrees inward
        let fifth = scene.screen_quad(fifth_id, identity).unwrap();

        // Shared vertical edges coincide in all three world coordinates.
        assert_points_close(main[1], second[0]);
        assert_points_close(main[2], second[3]);
        assert_points_close(main[0], third[1]);
        assert_points_close(main[3], third[2]);
        assert_points_close(second[1], fourth[0]);
        assert_points_close(second[2], fourth[3]);
        assert_points_close(third[0], fifth[1]);
        assert_points_close(third[3], fifth[2]);

        let second_screen = scene.screen(second_id).unwrap();
        let third_screen = scene.screen(third_id).unwrap();
        let fourth_screen = scene.screen(fourth_id).unwrap();
        let fifth_screen = scene.screen(fifth_id).unwrap();
        assert_eq!(second_screen.width, 4.2);
        assert_eq!(third_screen.width, 4.2);
        assert_eq!(fourth_screen.width, 4.2);
        assert_eq!(fifth_screen.width, 4.2);
        assert!(second_screen.transform.position[0] > 0.0);
        assert!(third_screen.transform.position[0] < 0.0);
        assert!(fourth_screen.transform.position[0] > second_screen.transform.position[0]);
        assert!(fifth_screen.transform.position[0] < third_screen.transform.position[0]);

        let expected = [
            (second_id, 15.0_f32),
            (third_id, -15.0_f32),
            (fourth_id, 30.0_f32),
            (fifth_id, -30.0_f32),
        ];
        for (id, degrees) in expected {
            let actual = scene.screen(id).unwrap().transform.rotation;
            let wanted = q_from_yaw_degrees(degrees);
            for i in 0..4 {
                assert!((actual[i] - wanted[i]).abs() < 1e-5);
            }
        }
    }


    #[test]
    fn ray_hits_center_of_main_screen() {
        let scene = SceneGraph::default();
        let hit = scene.hit_test_ray(
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0, 0.0],
        ).unwrap();
        assert_eq!(hit.screen_id, 1);
        assert!((hit.uv[0] - 0.5).abs() < 1.0e-5);
        assert!((hit.uv[1] - 0.5).abs() < 1.0e-5);
    }

    #[test]
    fn ray_misses_outside_screen_bounds() {
        let scene = SceneGraph::default();
        assert!(scene.hit_test_ray(
            [0.0, 0.0, 0.0],
            [0.9, 0.0, 1.0],
            [1.0, 0.0, 0.0, 0.0],
        ).is_none());
    }

    #[test]
    fn ray_hits_nearest_screen_in_front() {
        let mut scene = SceneGraph::default();
        let near = scene.add_screen();
        scene.screen_mut(near).unwrap().transform.position = [0.0, 0.0, 2.0];
        let hit = scene.hit_test_ray(
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0, 0.0],
        ).unwrap();
        assert_eq!(hit.screen_id, near);
    }

    #[test]
    fn screen_quad_uses_screen_transform_and_dimensions() {
        let scene = SceneGraph::default();
        let quad = scene.screen_quad(1, [1.0, 0.0, 0.0, 0.0]).unwrap();
        assert_eq!(quad[0], [-2.1, -1.18, 3.5]);
        assert_eq!(quad[2], [2.1, 1.18, 3.5]);
    }

    #[test]
    fn scene_screen_limit_is_enforced() {
        let mut scene = SceneGraph::default();
        while scene.screens().len() < MAX_SCREEN_ENTITIES { scene.add_screen(); }
        let last_id = scene.screens().last().unwrap().id;
        assert_eq!(scene.add_screen(), last_id);
        assert_eq!(scene.screens().len(), MAX_SCREEN_ENTITIES);
    }

    #[test]
    fn scene_can_add_and_remove_screens_but_keeps_one() {
        let mut scene = SceneGraph::default();
        let id = scene.add_screen();
        assert_eq!(scene.screens().len(), 2);
        assert!(scene.remove_screen(id));
        assert!(!scene.remove_screen(1));
        assert_eq!(scene.screens().len(), 1);
    }

    #[test]
    fn targeted_hit_test_preserves_out_of_bounds_uv_for_drag_clamping() {
        let scene = SceneGraph::default();
        let hit = scene.hit_test_screen_ray(
            1, [0.0, 0.0, 0.0], [3.0, 0.0, 3.5], [1.0, 0.0, 0.0, 0.0]
        ).expect("ray should intersect the main screen plane");
        assert!(hit.uv[0] > 1.0, "targeted intersection should retain off-screen UV");
    }

}
