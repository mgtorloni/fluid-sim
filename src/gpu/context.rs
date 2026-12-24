use crate::constants::SimulationParams;
use crate::gpu::particle::Particles;
use std::num::NonZeroU32;
use std::sync::Arc;
use wgpu::{self, util::DeviceExt};
use wgpu_profiler::{GpuProfiler, GpuProfilerSettings, Scope};
use wgpu_sort;
use winit::window::Window;

use super::particle::GpuParticle;
use super::pipelines::Pipelines;

pub struct GpuContext {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub surface: wgpu::Surface<'static>,
    pub size: winit::dpi::PhysicalSize<u32>,
    pub config: wgpu::SurfaceConfiguration,

    pub pipelines: Pipelines,
    pub constants_buffer: wgpu::Buffer,
    pub lookups_buffer: wgpu::Buffer,
    pub profiler: GpuProfiler,
    pub predicted_pos_buffer: wgpu::Buffer,
    pub sorter: wgpu_sort::GPUSorter,
    pub sort_buffers: wgpu_sort::SortBuffers,

    pub egui_ctx: egui::Context,
    pub egui_state: egui_winit::State,
    pub egui_renderer: egui_wgpu::Renderer,
}

impl GpuContext {
    pub async fn new(window: Arc<Window>, params: SimulationParams) -> Self {
        let size = window.inner_size();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance
            .create_surface(window.clone())
            .expect("Failed to create surface");
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: Some(&surface),
            })
            .await
            .expect("Failed to find GPU adapter");

        println!("Using GPU: {:?}", adapter.get_info().name);
        println!("Using Backend: {:?}", adapter.get_info().backend);

        let mut limits = wgpu::Limits::default();
        limits.max_storage_buffers_per_shader_stage = 12;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("GPU Device"),
                required_features: wgpu::Features::VERTEX_WRITABLE_STORAGE
                // The timing features are necessary for profiling.
                    | wgpu::Features::TIMESTAMP_QUERY,
                // | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS
                // | wgpu::Features::TIMESTAMP_QUERY_INSIDE_PASSES,
                required_limits: limits,
                ..Default::default()
            })
            .await
            .expect("Failed to open GPU device");
        let surface_caps = surface.get_capabilities(&adapter);

        let surface_format = surface_caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(surface_caps.formats[0]);

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: surface_format,
            width: size.width.max(1), // wgpu crashes if width/height are 0
            height: size.height.max(1),
            // we want raw GPU throughput readings, not refresh locked so we explicitly stop vsync
            present_mode: wgpu::PresentMode::AutoNoVsync,
            alpha_mode: surface_caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let initial_particles = GpuParticle::spawn_particles(&params, config.width, config.height);
        let positions: Vec<[f32; 2]> = initial_particles.iter().map(|p| p.pos).collect();
        let velocities: Vec<[f32; 2]> = initial_particles.iter().map(|p| p.vel).collect();
        let forces: Vec<[f32; 2]> = initial_particles.iter().map(|p| p.force).collect();
        let densities: Vec<f32> = initial_particles.iter().map(|p| p.density).collect();
        let pressures: Vec<f32> = initial_particles.iter().map(|p| p.pressure).collect();

        let particle_buffers = Particles {
            positions: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("positions"),
                contents: bytemuck::cast_slice(&positions),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            }),
            velocities: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("velocities"),
                contents: bytemuck::cast_slice(&velocities),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            }),
            forces: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("forces"),
                contents: bytemuck::cast_slice(&forces),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            }),
            densities: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("densities"),
                contents: bytemuck::cast_slice(&densities),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            }),
            pressures: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("pressures"),
                contents: bytemuck::cast_slice(&pressures),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            }),
        };
        let initial_predicted_pos: Vec<[f32; 2]> =
            initial_particles.iter().map(|p| p.pos).collect();
        let predicted_pos_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Predicted Pos Buffer"),
            contents: bytemuck::cast_slice(&initial_predicted_pos),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let constants_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Constants Buffer"),
            contents: bytemuck::cast_slice(&[params]),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let sorter = wgpu_sort::GPUSorter::new(&device, 32);
        let sort_buffers =
            sorter.create_sort_buffers(&device, NonZeroU32::new(params.no_particles).unwrap());

        let grid_width = (params.width / params.cell_size).floor() as u32;
        let grid_height = (params.height / params.cell_size).floor() as u32;
        let lookups_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Lookups Buffer"),
            size: (grid_width * grid_height * 8) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pipelines = Pipelines::new(
            &device,
            surface_format,
            particle_buffers,
            &constants_buffer,
            &sort_buffers,
            &lookups_buffer,
            &predicted_pos_buffer,
        );

        let egui_ctx = egui::Context::default();
        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            window.as_ref(),
            None,
            None,
            None,
        );
        let egui_renderer = egui_wgpu::Renderer::new(
            &device,
            surface_format,
            egui_wgpu::RendererOptions::default(),
        );
        let profiler = GpuProfiler::new(&device, GpuProfilerSettings::default()).unwrap();
        Self {
            surface,
            device,
            queue,
            size,
            config,
            pipelines,
            constants_buffer,
            lookups_buffer,
            predicted_pos_buffer,
            sort_buffers,
            sorter,
            egui_ctx,
            egui_state,
            egui_renderer,
            profiler,
        }
    }

    pub fn handle_window_event(&mut self, window: &Window, event: &winit::event::WindowEvent) {
        let _ = self.egui_state.on_window_event(window, event);
    }

    pub fn update_params(&self, params: &SimulationParams) {
        self.queue
            .write_buffer(&self.constants_buffer, 0, bytemuck::cast_slice(&[*params]));
    }

    pub fn resize(&mut self, new_size: winit::dpi::PhysicalSize<u32>) {
        if new_size.width > 0 && new_size.height > 0 {
            self.size = new_size;
            self.config.width = new_size.width;
            self.config.height = new_size.height;
            self.surface.configure(&self.device, &self.config);
        }
    }

    fn add_pipeline(
        &self,
        scope: &mut Scope<'_, wgpu::CommandEncoder>,
        pipeline: &wgpu::ComputePipeline,
        label: &str,
        workgroup_count: u32,
    ) {
        let mut compute_pass = scope.scoped_compute_pass(label);
        compute_pass.set_pipeline(pipeline);
        compute_pass.set_bind_group(0, &self.pipelines.bind_group, &[]);
        compute_pass.dispatch_workgroups(workgroup_count, 1, 1);
    }

    pub fn compute(&mut self, num_particles: u32) {
        // Frame pipeline (each pass reads the previous one's output):
        // hash    -> assign cell id to each particle
        // sort    -> reorder particle_ids by cell_id (radix on GPU)
        // clear   -> wipe lookups so empty cells don't keep stale ranges
        // lookups -> build per-cell [start, end) ranges from sorted ids
        // density -> per-particle density + pressure from neighbors
        // forces  -> pressure + gravity, reads density/pressure
        // physics -> integrate velocity/position, writes new predicted_pos

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Compute Encoder"),
            });
        let mut scope = self.profiler.scope("Compute", &mut encoder);
        let workgroup_count = (num_particles as f32 / 128.0).ceil() as u32;

        self.add_pipeline(
            &mut scope,
            &self.pipelines.hash,
            "assign cells",
            workgroup_count,
        );

        // Sorting is not profiled.
        self.sorter
            .sort(&mut scope, &self.queue, &self.sort_buffers, None);

        // Zero stale (start, end) ranges from last frame. build_lookups only
        // writes cells that contain a particle this frame, so cells that just
        // emptied would otherwise keep last frame's range, pointing into
        // the re-sorted particle_ids array at unrelated particles.
        // The SPH kernels return 0 outside influence_radius, so most of those stale
        // fetches contribute nothing. But occasionally a stale fetch hits a particle that is currently
        // near the query point, double-counting it. The error is invisible
        // visually, but to the extent of keeping the simulation as accurate as possible I think it is
        // worth keeping it.
        scope.clear_buffer(&self.lookups_buffer, 0, None);

        self.add_pipeline(
            &mut scope,
            &self.pipelines.lookups,
            "lookups",
            workgroup_count,
        );

        self.add_pipeline(
            &mut scope,
            &self.pipelines.density,
            "density",
            workgroup_count,
        );

        self.add_pipeline(
            &mut scope,
            &self.pipelines.forces,
            "forces",
            workgroup_count,
        );

        self.add_pipeline(
            &mut scope,
            &self.pipelines.physics,
            "physics",
            workgroup_count,
        );
        drop(scope);

        self.profiler.resolve_queries(&mut encoder);
        self.queue.submit(std::iter::once(encoder.finish()));
    }

    pub fn render(
        &mut self,
        window: &Window,
        ui_builder: impl FnOnce(&egui::Context),
        num_particles: u32,
    ) -> Result<(), wgpu::CurrentSurfaceTexture> {
        let raw_input = self.egui_state.take_egui_input(window);
        self.egui_ctx.begin_pass(raw_input);
        ui_builder(&self.egui_ctx);
        let full_output = self.egui_ctx.end_pass();
        self.egui_state
            .handle_platform_output(window, full_output.platform_output);
        let clipped_primitives = self
            .egui_ctx
            .tessellate(full_output.shapes, full_output.pixels_per_point);

        let output = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => frame,
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            error => return Err(error),
        };
        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Render Encoder"),
            });

        for (id, image_delta) in &full_output.textures_delta.set {
            self.egui_renderer
                .update_texture(&self.device, &self.queue, *id, image_delta);
        }
        let font_tex_id = egui::TextureId::default();
        if self.egui_renderer.texture(&font_tex_id).is_none() {
            self.egui_ctx.fonts(|fonts| {
                let image = fonts.image();
                let delta = egui::epaint::ImageDelta {
                    image: egui::epaint::ImageData::Color(std::sync::Arc::new(image)),
                    pos: None,
                    options: egui::epaint::textures::TextureOptions::LINEAR,
                };
                self.egui_renderer
                    .update_texture(&self.device, &self.queue, font_tex_id, &delta);
            });
        }
        let screen_descriptor = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point: window.scale_factor() as f32,
        };
        let egui_cmd_buffers = self.egui_renderer.update_buffers(
            &self.device,
            &self.queue,
            &mut encoder,
            &clipped_primitives,
            &screen_descriptor,
        );

        {
            let mut render_pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Particle Render Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.0,
                                g: 0.0,
                                b: 0.0,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: None,
                    occlusion_query_set: None,
                    timestamp_writes: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            render_pass.set_pipeline(&self.pipelines.render);
            render_pass.set_bind_group(0, &self.pipelines.bind_group, &[]);
            render_pass.draw(0..6, 0..num_particles);
        }

        {
            let mut render_pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("egui Render Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: None,
                    occlusion_query_set: None,
                    timestamp_writes: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            self.egui_renderer
                .render(&mut render_pass, &clipped_primitives, &screen_descriptor);
        }

        for id in &full_output.textures_delta.free {
            self.egui_renderer.free_texture(id);
        }

        self.queue.submit(std::iter::once(encoder.finish()));
        // self.queue.submit(
        //     egui_cmd_buffers
        //         .into_iter()
        //         .chain(std::iter::once(encoder.finish())),
        // );
        output.present();
        Ok(())
    }
}
