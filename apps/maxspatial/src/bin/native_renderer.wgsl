struct CameraUniforms {
    quaternion: vec4<f32>,
    view: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> camera: CameraUniforms;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
};

fn rotate_by_quaternion(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    let qv = q.xyz;
    let t = 2.0 * cross(qv, v);
    return v + q.w * t + cross(qv, t);
}

@vertex
fn vs_main(
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
) -> VertexOutput {
    let aspect = max(camera.view.z, 0.1);
    // Scene graph supplies world-space vertices; apply the camera transform once.
    let view_position = rotate_by_quaternion(camera.quaternion, position);

    var out: VertexOutput;
    if (view_position.z < 0.35) {
        out.clip_position = vec4<f32>(3.0, 3.0, 0.0, 1.0);
    } else {
        let depth = view_position.z;
        // Keep clip-space W equal to view-space depth. Dividing X/Y here
        // and forcing W=1 preserves vertex positions but makes UV interpolation
        // affine, which visibly shears the captured desktop as the plane turns.
        // Let the GPU perform the perspective divide and perspective-correct
        // interpolation instead.
        let x = 2.0 * view_position.x * 700.0 / (720.0 * aspect);
        let y = 2.0 * view_position.y * 700.0 / 720.0;
        // WebGPU NDC uses +Y upward; the viewport maps it to the top of the target.
        // Match the established CPU projection: screen_y = center_y - view_y * f.
        out.clip_position = vec4<f32>(x, y, 0.0, depth);
    }
    out.color = color;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return in.color;
}
