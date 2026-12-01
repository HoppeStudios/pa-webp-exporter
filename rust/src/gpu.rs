//! Cross-vendor headless GPU rasterization. No adapter names or vendor-specific APIs.
use anyhow::{ensure, Context, Result};
use resvg::{tiny_skia, usvg};
use vello::{
    kurbo::Affine, peniko::Color, AaConfig, AaSupport, RenderParams, RendererOptions, Scene,
};
pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: vello::Renderer,
    pub description: String,
    target: Option<(u32, wgpu::Texture, wgpu::Buffer, u32)>,
}
impl Gpu {
    pub fn new() -> Result<Self> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12 | wgpu::Backends::VULKAN,
            ..Default::default()
        });
        let mut errors = vec![];
        // Try every hardware adapter. A broken or unsupported preferred adapter
        // must not hide another compatible integrated/discrete GPU.
        let mut adapters =
            instance.enumerate_adapters(wgpu::Backends::DX12 | wgpu::Backends::VULKAN);
        adapters.sort_by_key(|a| match a.get_info().device_type {
            wgpu::DeviceType::DiscreteGpu => 0,
            wgpu::DeviceType::IntegratedGpu => 1,
            wgpu::DeviceType::VirtualGpu => 2,
            _ => 3,
        });
        for adapter in adapters {
            let info = adapter.get_info();
            if info.device_type == wgpu::DeviceType::Cpu {
                continue;
            }
            let result = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("PA replay rasterizer"),
                required_features: adapter.features()
                    & (wgpu::Features::CLEAR_TEXTURE | wgpu::Features::PIPELINE_CACHE),
                required_limits: wgpu::Limits::default(),
                ..Default::default()
            }));
            match result {
                Ok((device, queue)) => match vello::Renderer::new(
                    &device,
                    RendererOptions {
                        use_cpu: false,
                        antialiasing_support: AaSupport::area_only(),
                        num_init_threads: std::num::NonZeroUsize::new(2),
                        ..Default::default()
                    },
                ) {
                    Ok(renderer) => {
                        return Ok(Self {
                            device,
                            queue,
                            renderer,
                            description: format!("{} / {:?}", info.name, info.backend),
                            target: None,
                        })
                    }
                    Err(error) => errors.push(format!("{}: {error}", info.name)),
                },
                Err(error) => errors.push(format!("{}: {error}", info.name)),
            }
        }
        anyhow::bail!(
            "No compatible hardware GPU (DirectX 12 / Vulkan). {}",
            errors.join("; ")
        )
    }
    pub fn render(&mut self, tree: &usvg::Tree, width: u32) -> Result<tiny_skia::Pixmap> {
        let height = width * 9 / 16;
        if self.target.as_ref().is_none_or(|t| t.0 != width) {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Replay frame"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let row = (width * 4).div_ceil(256) * 256;
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Replay readback"),
                size: row as u64 * height as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            self.target = Some((width, texture, buffer, row));
        }
        let scene = vello_svg::render_tree(tree);
        let mut scaled = Scene::new();
        scaled.append(&scene, Some(Affine::scale(width as f64 / 1600.)));
        let (_, texture, buffer, row) = self.target.as_ref().unwrap();
        self.renderer.render_to_texture(
            &self.device,
            &self.queue,
            &scaled,
            &texture.create_view(&Default::default()),
            &RenderParams {
                base_color: Color::BLACK,
                width,
                height,
                antialiasing_method: AaConfig::Area,
            },
        )?;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(*row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        self.device.poll(wgpu::PollType::Wait)?;
        receiver
            .recv_timeout(std::time::Duration::from_secs(30))
            .context("GPU readback timeout")??;
        let mapped = buffer.slice(..).get_mapped_range();
        let mut image =
            tiny_skia::Pixmap::new(width, height).context("Invalid frame dimensions")?;
        for (src, dst) in mapped
            .chunks_exact(*row as usize)
            .zip(image.data_mut().chunks_exact_mut(width as usize * 4))
        {
            dst.copy_from_slice(&src[..width as usize * 4]);
        }
        drop(mapped);
        buffer.unmap();
        ensure!(
            image.data().chunks_exact(4).all(|p| p[3] == 255),
            "GPU produced a non-opaque replay frame"
        );
        Ok(image)
    }
}
