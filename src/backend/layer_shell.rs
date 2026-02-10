use std::os::raw::c_void;
use std::time::Duration;

use anyhow::{anyhow, Result};

use calloop_wayland_source::WaylandSource;
use smithay::{
    backend::{
        egl::{
            context::{GlAttributes, PixelFormatRequirements},
            display::EGLDisplay,
            native::EGLNativeDisplay,
            native::EGLPlatform,
            EGLContext, EGLSurface,
        },
        renderer::{
            damage::OutputDamageTracker,
            element::surface::WaylandSurfaceRenderElement,
            gles::{GlesRenderer, GlesTarget, GlesTexProgram},
            Bind,
        },
    },
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::calloop::{EventLoop, LoopSignal},
    utils::{Physical, Rectangle, Size, Transform},
};
use smithay_client_toolkit::{
    compositor::{
        CompositorHandler as ClientCompositorHandler, CompositorState as ClientCompositorState,
    },
    delegate_compositor as delegate_client_compositor, delegate_layer as delegate_client_layer,
    delegate_output as delegate_client_output, delegate_registry as delegate_client_registry,
    delegate_seat as delegate_client_seat,
    output::{OutputHandler as ClientOutputHandler, OutputState as ClientOutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{SeatHandler, SeatState},
    shell::{
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
        WaylandSurface,
    },
};
use wayland_client::{
    globals::registry_queue_init,
    protocol::{wl_output, wl_surface},
    Connection, Proxy, QueueHandle,
};
use wayland_egl::WlEglSurface;

use crate::Dockland;

// We are using the Dockland event loop and do not implement
// our own sub eventloop thing like winit. So we delegate to Dockland
// and access the backend from there.
#[derive(Debug)]
pub struct LayerShellBackend {
    pub size: Size<i32, Physical>,

    pub registry_state: RegistryState,
    pub client_output_state: ClientOutputState,

    pub layer_surface: LayerSurface,
    pub render_surface: EGLSurface,
    pub renderer: GlesRenderer,
    pub window_shader: GlesTexProgram,

    pub output: Output,
    pub damage_tracker: OutputDamageTracker,

    pub configured: bool,

    pub loop_signal: LoopSignal,

    pub _egl_display: EGLDisplay,
}

impl LayerShellBackend {
    fn resize(&mut self, size: (u32, u32)) {
        let new_size = Size::from((size.0 as i32, size.1 as i32));
        if !new_size.is_empty() {
            self.size = new_size;
        }
    }
}

// Registry delegate
impl ProvidesRegistryState for Dockland {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.backend.as_mut().unwrap().registry_state
    }
    registry_handlers![ClientOutputState];
}

delegate_client_registry!(Dockland);

// Output delegate
impl ClientOutputHandler for Dockland {
    fn output_state(&mut self) -> &mut ClientOutputState {
        &mut self.backend.as_mut().unwrap().client_output_state
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}
delegate_client_output!(Dockland);

impl ClientCompositorHandler for Dockland {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: i32,
    ) {
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        self.render_frame(qh).unwrap()
    }

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}
delegate_client_compositor!(Dockland);

impl LayerShellHandler for Dockland {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.backend.as_mut().unwrap().loop_signal.stop();
    }

    /// Implemnent configure
    fn configure(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        _: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        let backend = self.backend.as_mut().unwrap();
        backend.resize(configure.new_size);

        let mode = Mode {
            size: backend.size,
            refresh: 60_000,
        };
        backend
            .output
            .change_current_state(Some(mode), None, None, None);

        backend
            .render_surface
            .resize(backend.size.w, backend.size.h, 0, 0);

        if !backend.configured {
            backend.configured = true;
            self.render_frame(qh).unwrap()
        }
    }
}
delegate_client_layer!(Dockland);

struct WaylandClientDisplay {
    display_ptr: *mut c_void,
}

unsafe impl Send for WaylandClientDisplay {}

impl EGLNativeDisplay for WaylandClientDisplay {
    fn supported_platforms(&self) -> Vec<EGLPlatform<'_>> {
        vec![
            EGLPlatform::new(
                smithay::backend::egl::ffi::egl::PLATFORM_WAYLAND_KHR,
                "PLATFORM_WAYLAND_KHR",
                self.display_ptr,
                vec![smithay::backend::egl::ffi::egl::NONE as i32],
                &["EGL_KHR_platform_wayland"],
            ),
            EGLPlatform::new(
                smithay::backend::egl::ffi::egl::PLATFORM_WAYLAND_EXT,
                "PLATFORM_WAYLAND_EXT",
                self.display_ptr,
                vec![smithay::backend::egl::ffi::egl::NONE as i32],
                &["EGL_EXT_platform_wayland"],
            ),
        ]
    }
}

/// Initialize a layer shell surface with egl context.
pub fn layer_shell_init(event_loop: &mut EventLoop<Dockland>, state: &mut Dockland) -> Result<()> {
    // Connect to host compositor
    let conn = Connection::connect_to_env()?;
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh: QueueHandle<Dockland> = event_queue.handle();

    // Bind SCTK protocols
    let compositor_state = ClientCompositorState::bind(&globals, &qh)?;
    let layer_shell = LayerShell::bind(&globals, &qh)?;

    // Create layer surface
    let surface = compositor_state.create_surface(&qh);
    let layer_surface =
        layer_shell.create_layer_surface(&qh, surface, Layer::Overlay, Some("dockland"), None);

    let width: u32 = 420;
    let height: u32 = 10;
    let size: Size<i32, Physical> = Size::from((width as i32, height as i32));

    layer_surface.set_size(width, height);
    layer_surface.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT);
    layer_surface.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
    layer_surface.commit();

    // Initialize EGL context
    let display_ptr = conn.backend().display_ptr() as *mut c_void;
    let native_display = WaylandClientDisplay { display_ptr };
    let egl_display = unsafe { EGLDisplay::new(native_display)? };

    let gl_attr = GlAttributes {
        version: (3, 0),
        profile: None,
        debug: cfg!(debug_assertions),
        vsync: false,
    };

    let egl_context =
        EGLContext::new_with_config(&egl_display, gl_attr, PixelFormatRequirements::_10_bit())
            .or_else(|_| {
                EGLContext::new_with_config(
                    &egl_display,
                    gl_attr,
                    PixelFormatRequirements::_8_bit(),
                )
            })?;

    let wl_egl_surface = WlEglSurface::new(layer_surface.wl_surface().id(), size.w, size.h)?;

    let render_surface = unsafe {
        EGLSurface::new(
            &egl_display,
            egl_context.pixel_format().unwrap(),
            egl_context.config_id(),
            wl_egl_surface,
        )
        .map_err(|e| anyhow!("EGL surface creation failed: {e}"))?
    };

    let _ = egl_context.unbind();
    let mut renderer = unsafe { GlesRenderer::new(egl_context)? };

    // Compile shaders
    let window_shader = crate::shaders::compile_window_shader(&mut renderer)?;

    // Add output
    let mode = Mode {
        size: size,
        refresh: 60_000,
    };
    let output = Output::new(
        "dockland-0".to_string(),
        PhysicalProperties {
            size: (0, 0).into(), // in mm
            subpixel: Subpixel::Unknown,
            make: "Dockland".into(),
            model: "LayerShell".into(),
        },
    );
    let _global = output.create_global::<Dockland>(&state.display_handle);
    output.change_current_state(
        Some(mode),
        Some(Transform::Flipped180),
        None,
        Some((0, 0).into()),
    );
    output.set_preferred(mode);
    state.space.map_output(&output, (0, 0));

    let damage_tracker = OutputDamageTracker::from_output(&output);

    // Get the loop signal, used to stop the event loop
    let loop_signal = event_loop.get_signal();

    // Store backend in Dockland
    state.backend = Some(LayerShellBackend {
        _egl_display: egl_display,

        registry_state: RegistryState::new(&globals),
        client_output_state: ClientOutputState::new(&globals, &qh),

        configured: false,

        layer_surface,
        render_surface,
        renderer,
        output,
        damage_tracker,
        size,
        window_shader,

        loop_signal,
    });

    // Insert wayland client event source — dispatches host compositor events into Dockland
    WaylandSource::new(conn, event_queue)
        .insert(event_loop.handle())
        .map_err(|e| anyhow!("Failed to insert WaylandSource: {e}"))?;

    Ok(())
}
