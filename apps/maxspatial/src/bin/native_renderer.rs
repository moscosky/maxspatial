//! Native wgpu 3D preview renderer embedded in egui.
//!
//! The scene is submitted as line-list vertices plus independently textured
//! screen quads. Camera transform and perspective projection run on the GPU.

use eframe::egui;
use eframe::egui_wgpu::{self, wgpu};
use rokid_core::SceneLine;
use rokid_platform::DesktopFrame;
use std::{collections::HashMap, ops::Range, sync::Arc};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    position: [f32; 3],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CameraUniforms {
    quaternion: [f32; 4],
    view: [f32; 4], // reserved, reserved, aspect ratio, reserved
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ScreenVertex {
    position: [f32; 3],
    uv: [f32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureFitMode {
    Fit,
    Fill,
    Stretch,
}

struct GpuScreenTexture {
    _texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    size: (u32, u32),
    sequence: Option<u64>,
}

#[derive(Clone)]
pub struct ScreenCaptureRender {
    pub screen_id: u64,
    pub quad: [[f32; 3]; 4],
    pub frame: Arc<DesktopFrame>,
    pub fit: TextureFitMode,
}

struct NativeGpuResources {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniform_buffer: wgpu::Buffer,
    vertex_buffer: wgpu::Buffer,
    screen_pipeline: wgpu::RenderPipeline,
    screen_texture_layout: wgpu::BindGroupLayout,
    screen_sampler: wgpu::Sampler,
    screen_vertex_buffer: wgpu::Buffer,
    screen_textures: HashMap<u64, GpuScreenTexture>,
}

impl NativeGpuResources {
    fn initialize(cc: &eframe::CreationContext<'_>) -> bool {
        let Some(render_state) = cc.wgpu_render_state.as_ref() else { return false; };
        let device = &render_state.device;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("maxspatial-native-3d-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("native_renderer.wgsl").into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("maxspatial-camera-layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<CameraUniforms>() as u64),
                },
                count: None,
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("maxspatial-native-3d-pipeline-layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        const ATTRIBUTES: [wgpu::VertexAttribute; 2] =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("maxspatial-native-3d-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &ATTRIBUTES,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: render_state.target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let screen_texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("maxspatial-screen-texture-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let screen_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("maxspatial-screen-texture-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("screen_texture.wgsl").into()),
        });
        let screen_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("maxspatial-screen-texture-pipeline-layout"),
            bind_group_layouts: &[Some(&bind_group_layout), Some(&screen_texture_layout)],
            immediate_size: 0,
        });
        const SCREEN_ATTRIBUTES: [wgpu::VertexAttribute; 2] =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2];
        let screen_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("maxspatial-screen-texture-pipeline"),
            layout: Some(&screen_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &screen_shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<ScreenVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &SCREEN_ATTRIBUTES,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &screen_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: render_state.target_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let screen_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("maxspatial-screen-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let screen_vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("maxspatial-screen-quad-vertices"),
            size: ((6 * 32) * std::mem::size_of::<ScreenVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("maxspatial-camera-uniforms"),
            size: std::mem::size_of::<CameraUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("maxspatial-camera-bind-group"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        // The current scene uses fewer than 80 vertices. Reserve room for the
        // next iteration's additional screen entities without reallocating.
        let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("maxspatial-scene-vertices"),
            size: (8192 * std::mem::size_of::<Vertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let resources = Self {
            pipeline, bind_group, uniform_buffer, vertex_buffer,
            screen_pipeline, screen_texture_layout, screen_sampler, screen_vertex_buffer,
            screen_textures: HashMap::new(),
        };
        render_state.renderer.write().callback_resources.insert(resources);
        true
    }
}

#[derive(Clone)]
struct NativeSceneCallback {
    uniforms: CameraUniforms,
    vertices: Vec<Vertex>,
    screen_vertices: Vec<ScreenVertex>,
    screen_draws: Vec<(u64, Range<u32>)>,
    captures: Vec<ScreenCaptureRender>,
}

impl egui_wgpu::CallbackTrait for NativeSceneCallback {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &egui_wgpu::ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(resources) = callback_resources.get_mut::<NativeGpuResources>() {
            queue.write_buffer(&resources.uniform_buffer, 0, bytemuck::bytes_of(&self.uniforms));
            if !self.vertices.is_empty() {
                queue.write_buffer(&resources.vertex_buffer, 0, bytemuck::cast_slice(&self.vertices));
            }

            let active_ids: std::collections::HashSet<u64> =
                self.captures.iter().map(|capture| capture.screen_id).collect();
            resources.screen_textures.retain(|id, _| active_ids.contains(id));

            for capture in &self.captures {
                let frame = &capture.frame;
                if frame.width == 0 || frame.height == 0
                    || frame.rgba.len() < frame.width as usize * frame.height as usize * 4
                {
                    continue;
                }

                let dimensions = (frame.width, frame.height);
                let needs_texture = resources.screen_textures
                    .get(&capture.screen_id)
                    .is_none_or(|texture| texture.size != dimensions);

                if needs_texture {
                    let texture = _device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("maxspatial-captured-desktop-texture"),
                        size: wgpu::Extent3d {
                            width: frame.width,
                            height: frame.height,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba8UnormSrgb,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                        view_formats: &[],
                    });
                    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                    let bind_group = _device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("maxspatial-captured-desktop-bind-group"),
                        layout: &resources.screen_texture_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::TextureView(&view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::Sampler(&resources.screen_sampler),
                            },
                        ],
                    });
                    resources.screen_textures.insert(capture.screen_id, GpuScreenTexture {
                        _texture: texture,
                        bind_group,
                        size: dimensions,
                        sequence: None,
                    });
                }

                if let Some(gpu_texture) = resources.screen_textures.get_mut(&capture.screen_id) {
                    if gpu_texture.sequence != Some(frame.sequence) {
                        queue.write_texture(
                            wgpu::TexelCopyTextureInfo {
                                texture: &gpu_texture._texture,
                                mip_level: 0,
                                origin: wgpu::Origin3d::ZERO,
                                aspect: wgpu::TextureAspect::All,
                            },
                            &frame.rgba,
                            wgpu::TexelCopyBufferLayout {
                                offset: 0,
                                bytes_per_row: Some(frame.width * 4),
                                rows_per_image: Some(frame.height),
                            },
                            wgpu::Extent3d {
                                width: frame.width,
                                height: frame.height,
                                depth_or_array_layers: 1,
                            },
                        );
                        gpu_texture.sequence = Some(frame.sequence);
                    }
                }
            }

            if !self.screen_vertices.is_empty() {
                queue.write_buffer(
                    &resources.screen_vertex_buffer,
                    0,
                    bytemuck::cast_slice(&self.screen_vertices),
                );
            }
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &egui_wgpu::CallbackResources,
    ) {
        if let Some(resources) = callback_resources.get::<NativeGpuResources>() {
            if !self.screen_draws.is_empty() {
                render_pass.set_pipeline(&resources.screen_pipeline);
                render_pass.set_bind_group(0, &resources.bind_group, &[]);
                render_pass.set_vertex_buffer(0, resources.screen_vertex_buffer.slice(..));
                for (screen_id, range) in &self.screen_draws {
                    if let Some(texture) = resources.screen_textures.get(screen_id) {
                        render_pass.set_bind_group(1, &texture.bind_group, &[]);
                        render_pass.draw(range.clone(), 0..1);
                    }
                }
            }
            render_pass.set_pipeline(&resources.pipeline);
            render_pass.set_bind_group(0, &resources.bind_group, &[]);
            render_pass.set_vertex_buffer(0, resources.vertex_buffer.slice(..));
            render_pass.draw(0..self.vertices.len() as u32, 0..1);
        }
    }
}

fn color(rgb: [u8; 3]) -> [f32; 4] {
    [rgb[0] as f32 / 255.0, rgb[1] as f32 / 255.0, rgb[2] as f32 / 255.0, 1.0]
}

fn scene_vertices(lines: &[SceneLine]) -> Vec<Vertex> {
    let mut vertices = Vec::with_capacity(lines.len() * 2);
    for line in lines {
        let c = color(line.color);
        vertices.push(Vertex { position: line.start, color: c });
        vertices.push(Vertex { position: line.end, color: c });
    }
    vertices
}

pub fn initialize(cc: &eframe::CreationContext<'_>) -> bool {
    NativeGpuResources::initialize(cc)
}


fn distance3(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn map_screen_texture(
    mut corners: [[f32; 3]; 4],
    source_aspect: f32,
    mode: TextureFitMode,
) -> ([[f32; 3]; 4], [[f32; 2]; 4]) {
    let width = distance3(corners[0], corners[1]).max(1.0e-4);
    let height = distance3(corners[0], corners[3]).max(1.0e-4);
    let target_aspect = width / height;
    let source_aspect = source_aspect.max(1.0e-4);
    let mut uv = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];

    match mode {
        TextureFitMode::Stretch => {}
        TextureFitMode::Fill => {
            if source_aspect > target_aspect {
                let visible = (target_aspect / source_aspect).clamp(0.0, 1.0);
                let inset = (1.0 - visible) * 0.5;
                uv = [[inset, 1.0], [1.0 - inset, 1.0],
                      [1.0 - inset, 0.0], [inset, 0.0]];
            } else if source_aspect < target_aspect {
                let visible = (source_aspect / target_aspect).clamp(0.0, 1.0);
                let inset = (1.0 - visible) * 0.5;
                uv = [[0.0, 1.0 - inset], [1.0, 1.0 - inset],
                      [1.0, inset], [0.0, inset]];
            }
        }
        TextureFitMode::Fit => {
            let (sx, sy) = if source_aspect > target_aspect {
                (1.0, target_aspect / source_aspect)
            } else {
                (source_aspect / target_aspect, 1.0)
            };
            let center = [
                corners.iter().map(|p| p[0]).sum::<f32>() * 0.25,
                corners.iter().map(|p| p[1]).sum::<f32>() * 0.25,
                corners.iter().map(|p| p[2]).sum::<f32>() * 0.25,
            ];
            let right = [
                (corners[1][0] - corners[0][0]) / width,
                (corners[1][1] - corners[0][1]) / width,
                (corners[1][2] - corners[0][2]) / width,
            ];
            let up = [
                (corners[3][0] - corners[0][0]) / height,
                (corners[3][1] - corners[0][1]) / height,
                (corners[3][2] - corners[0][2]) / height,
            ];
            for corner in &mut corners {
                let d = [corner[0] - center[0], corner[1] - center[1], corner[2] - center[2]];
                let horizontal = d[0] * right[0] + d[1] * right[1] + d[2] * right[2];
                let vertical = d[0] * up[0] + d[1] * up[1] + d[2] * up[2];
                let hd = horizontal * (sx - 1.0);
                let vd = vertical * (sy - 1.0);
                corner[0] += right[0] * hd + up[0] * vd;
                corner[1] += right[1] * hd + up[1] * vd;
                corner[2] += right[2] * hd + up[2] * vd;
            }
        }
    }
    (corners, uv)
}

pub fn add_to_painter(
    painter: &egui::Painter,
    rect: egui::Rect,
    view_q: [f32; 4],
    lines: &[SceneLine],
    captures: Vec<ScreenCaptureRender>,
) {
    let uniforms = CameraUniforms {
        // Core quaternions are [w, x, y, z]; WGSL vector swizzles use [x, y, z, w].
        quaternion: [view_q[1], view_q[2], view_q[3], view_q[0]],
        view: [0.0, 0.0, (rect.width() / rect.height().max(1.0)).max(0.1), 0.0],
    };
    let mut screen_vertices = Vec::with_capacity(captures.len() * 6);
    let mut screen_draws = Vec::with_capacity(captures.len());
    for capture in &captures {
        if capture.frame.width == 0 || capture.frame.height == 0 {
            continue;
        }
        let source_aspect = capture.frame.width as f32 / capture.frame.height as f32;
        let (mapped, uv) = map_screen_texture(capture.quad, source_aspect, capture.fit);
        let start = screen_vertices.len() as u32;
        screen_vertices.extend_from_slice(&[
            ScreenVertex { position: mapped[0], uv: uv[0] },
            ScreenVertex { position: mapped[1], uv: uv[1] },
            ScreenVertex { position: mapped[2], uv: uv[2] },
            ScreenVertex { position: mapped[0], uv: uv[0] },
            ScreenVertex { position: mapped[2], uv: uv[2] },
            ScreenVertex { position: mapped[3], uv: uv[3] },
        ]);
        screen_draws.push((capture.screen_id, start..start + 6));
    }
    let callback = NativeSceneCallback {
        uniforms,
        vertices: scene_vertices(lines),
        screen_vertices,
        screen_draws,
        captures,
    };
    painter.add(egui_wgpu::Callback::new_paint_callback(rect, callback));
}


#[cfg(test)]
mod texture_mapping_tests {
    use super::*;

    fn width(corners: [[f32; 3]; 4]) -> f32 {
        distance3(corners[0], corners[1])
    }

    fn height(corners: [[f32; 3]; 4]) -> f32 {
        distance3(corners[0], corners[3])
    }

    fn quad() -> [[f32; 3]; 4] {
        [[-2.0, -1.0, 3.0], [2.0, -1.0, 3.0], [2.0, 1.0, 3.0], [-2.0, 1.0, 3.0]]
    }

    #[test]
    fn fit_preserves_source_aspect_without_cropping() {
        let (mapped, uv) = map_screen_texture(quad(), 1.0, TextureFitMode::Fit);
        assert!((width(mapped) - 2.0).abs() < 1.0e-5);
        assert!((height(mapped) - 2.0).abs() < 1.0e-5);
        assert_eq!(uv, [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]);
    }

    #[test]
    fn fill_crops_source_edges_to_preserve_aspect() {
        // The target quad is 4:2 (2:1); a 4:1 source must lose
        // one quarter of its width on each side to fill it without distortion.
        let (mapped, uv) = map_screen_texture(quad(), 4.0, TextureFitMode::Fill);
        assert_eq!(mapped, quad());
        assert!((uv[0][0] - 0.25).abs() < 1.0e-5);
        assert!((uv[1][0] - 0.75).abs() < 1.0e-5);
    }

    #[test]
    fn fill_does_not_crop_when_aspects_already_match() {
        let (_, uv) = map_screen_texture(quad(), 2.0, TextureFitMode::Fill);
        assert_eq!(uv, [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]);
    }

    #[test]
    fn stretch_uses_full_quad_and_full_texture() {
        let (mapped, uv) = map_screen_texture(quad(), 1.0, TextureFitMode::Stretch);
        assert_eq!(mapped, quad());
        assert_eq!(uv, [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]);
    }
}
