//! The scene: one cube with a pixel-art texture made here, a depth buffer, a matrix a frame.

use std::time::Instant;

use raw_window_handle::{OrbitalDisplayHandle, OrbitalWindowHandle, RawDisplayHandle, RawWindowHandle};
use wgpu::util::DeviceExt;

use crate::report;

const WIDTH: u32 = 1920;
const HEIGHT: u32 = 1080;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const TEXELS: u32 = 16;

const SHADER: &str = r"
struct Frame { transform: mat4x4<f32> }
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var image: texture_2d<f32>;
@group(0) @binding(2) var nearest: sampler;

struct Vertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) light: f32,
}

@vertex fn vertex(@builtin(vertex_index) index: u32) -> Vertex {
    // Six faces of two triangles: the face gives a normal and two edges, the corner the rest.
    var normals = array(vec3f(0, 0, 1), vec3f(0, 0, -1), vec3f(1, 0, 0),
                        vec3f(-1, 0, 0), vec3f(0, 1, 0), vec3f(0, -1, 0));
    var rights = array(vec3f(1, 0, 0), vec3f(-1, 0, 0), vec3f(0, 0, -1),
                       vec3f(0, 0, 1), vec3f(1, 0, 0), vec3f(1, 0, 0));
    var corners = array(vec2f(0, 0), vec2f(1, 0), vec2f(1, 1), vec2f(0, 0), vec2f(1, 1), vec2f(0, 1));
    var lights = array(0.8, 0.6, 0.7, 0.7, 1.0, 0.45);
    let face = index / 6u;
    let corner = corners[index % 6u];
    let normal = normals[face];
    let right = rights[face];
    let up = cross(normal, right);
    let position = normal + right * (2.0 * corner.x - 1.0) + up * (2.0 * corner.y - 1.0);
    return Vertex(frame.transform * vec4f(position, 1.0), vec2f(corner.x, 1.0 - corner.y), lights[face]);
}

@fragment fn fragment(input: Vertex) -> @location(0) vec4<f32> {
    let colour = textureSample(image, nearest, input.uv);
    return vec4f(colour.rgb * input.light, 1.0);
}
";

type Matrix = [[f32; 4]; 4];

/// Column-major product `a * b`.
fn multiply(a: Matrix, b: Matrix) -> Matrix {
    std::array::from_fn(|column| {
        std::array::from_fn(|row| (0..4).map(|k| a[k][row] * b[column][k]).sum())
    })
}

/// The cube turned by `angle`, seen from a little above, in perspective (depth 0 to 1).
fn transform(angle: f32) -> Matrix {
    let (s, c) = angle.sin_cos();
    let spin = [[c, 0.0, -s, 0.0], [0.0, 1.0, 0.0, 0.0], [s, 0.0, c, 0.0], [0.0, 0.0, 0.0, 1.0]];
    let (s, c) = 0.55f32.sin_cos();
    let tilt = [[1.0, 0.0, 0.0, 0.0], [0.0, c, s, 0.0], [0.0, -s, c, 0.0], [0.0, 0.0, -5.0, 1.0]];
    let (near, far, f) = (0.1, 100.0, 1.0 / (0.8f32 / 2.0).tan());
    let projection = [
        [f * HEIGHT as f32 / WIDTH as f32, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, far / (near - far), -1.0],
        [0.0, 0.0, near * far / (near - far), 0.0],
    ];
    multiply(projection, multiply(tilt, spin))
}

/// Turf over earth, in squares: original pixels, from a small hash.
fn texture() -> Vec<u8> {
    let mut pixels = Vec::new();
    for y in 0..TEXELS {
        for x in 0..TEXELS {
            let noise = (x.wrapping_mul(73) ^ y.wrapping_mul(151)).wrapping_mul(2_654_435_761) >> 27;
            let turf = y < 3 + (noise & 2);
            let base: [u32; 3] = if turf { [72, 150, 52] } else { [130, 92, 60] };
            pixels.extend(base.map(|channel| (channel + noise - 16) as u8));
            pixels.push(255);
        }
    }
    pixels
}

fn step(name: &str) {
    report::line(&format!("step {name}"));
}

pub fn run() -> Result<(), String> {
    step("instance");
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });

    step("surface");
    // The patched wgpu-hal takes any handle for the console's one screen.
    let target = wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: Some(RawDisplayHandle::Orbital(OrbitalDisplayHandle::new())),
        raw_window_handle: RawWindowHandle::Orbital(OrbitalWindowHandle::new(std::ptr::NonNull::dangling())),
    };
    // SAFETY: the handle is never dereferenced.
    let surface = unsafe { instance.create_surface_unsafe(target) }.map_err(|e| format!("surface: {e}"))?;

    step("adapter");
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        compatible_surface: Some(&surface),
        ..Default::default()
    }))
    .map_err(|e| format!("adapter: {e}"))?;
    let information = adapter.get_info();
    report::line(&format!("     {} ({:?})", information.name, information.backend));
    report::line(&format!("     features {:?}", adapter.features()));
    let limits = adapter.limits();
    report::line(&format!(
        "     max texture {}, max buffer {} MiB, {} sampled textures",
        limits.max_texture_dimension_2d,
        limits.max_buffer_size >> 20,
        limits.max_sampled_textures_per_shader_stage
    ));

    step("device");
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: limits,
        ..Default::default()
    }))
    .map_err(|e| format!("device: {e}"))?;
    device.on_uncaptured_error(std::sync::Arc::new(|error| {
        report::line(&format!("ERROR {error}"));
    }));

    step("configure");
    let capabilities = surface.get_capabilities(&adapter);
    report::line(&format!("     formats {:?}, modes {:?}", capabilities.formats, capabilities.present_modes));
    let mut config = surface
        .get_default_config(&adapter, WIDTH, HEIGHT)
        .ok_or("the surface has no configuration")?;
    // Colours go to the screen as they are written.
    config.format = *capabilities
        .formats
        .iter()
        .find(|f| matches!(f, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm))
        .ok_or("no linear surface format")?;
    config.present_mode = wgpu::PresentMode::Fifo;
    surface.configure(&device, &config);

    step("resources");
    let frame = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: size_of::<Matrix>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let size = wgpu::Extent3d { width: TEXELS, height: TEXELS, depth_or_array_layers: 1 };
    let descriptor = |format, size, usage| wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    };
    let image = device.create_texture_with_data(
        &queue,
        &descriptor(wgpu::TextureFormat::Rgba8Unorm, size, wgpu::TextureUsages::TEXTURE_BINDING),
        wgpu::util::TextureDataOrder::LayerMajor,
        &texture(),
    );
    let screen = wgpu::Extent3d { width: WIDTH, height: HEIGHT, depth_or_array_layers: 1 };
    let depth = device
        .create_texture(&descriptor(DEPTH, screen, wgpu::TextureUsages::RENDER_ATTACHMENT))
        .create_view(&Default::default());

    step("shaders and pipeline");
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState { cull_mode: Some(wgpu::Face::Back), ..Default::default() },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fragment"),
            compilation_options: Default::default(),
            targets: &[Some(config.format.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    let sampler = device.create_sampler(&Default::default());
    let view = image.create_view(&Default::default());
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: frame.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sampler) },
        ],
    });

    step("frames");
    let start = Instant::now();
    let mut window = Instant::now();
    let mut frames = 0u64;
    let mut missed = 0u64;
    loop {
        let target = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            other => {
                missed += 1;
                if missed > 100 {
                    return Err(format!("no surface texture: {other:?}"));
                }
                surface.configure(&device, &config);
                continue;
            }
        };
        let matrix = transform(start.elapsed().as_secs_f32() * 0.8);
        let bytes: Vec<u8> = matrix.iter().flatten().flat_map(|v| v.to_ne_bytes()).collect();
        queue.write_buffer(&frame, 0, &bytes);
        let color = target.texture.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.45, g: 0.65, b: 0.95, a: 1.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..36, 0..1);
        }
        queue.submit([encoder.finish()]);
        queue.present(target);
        frames += 1;
        if frames == 1 {
            report::line("     first frame presented");
        }
        if frames % 300 == 0 {
            let rate = 300.0 / window.elapsed().as_secs_f64();
            window = Instant::now();
            report::line(&format!("     frame {frames}: {rate:.1} fps, {missed} missed"));
            if frames == 300 {
                report::line("ok   cube");
                report::notify(&format!("Horizon wgpu : OK, {rate:.0} images/s"));
            }
        }
    }
}
