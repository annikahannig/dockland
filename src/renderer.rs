use std::os::raw::c_void;
use std::time::Duration;

use anyhow::{anyhow, Result};

use calloop_wayland_source::WaylandSource;
use smithay::{
    backend::{
        allocator::Fourcc,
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
            gles::{ffi, GlesError, GlesRenderer, GlesTexProgram, GlesTexture, Uniform},
            utils::CommitCounter,
            Bind,
        },
    },
    desktop::{PopupManager, Space, Window, WindowSurfaceType},
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::calloop::{EventLoop, LoopSignal},
    utils::{Buffer, Logical, Physical, Point, Rectangle, Scale, Size, Transform},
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
    delegate_dispatch,
    globals::registry_queue_init,
    protocol::{wl_output, wl_registry, wl_surface},
    Connection, Proxy, QueueHandle,
};

use smithay::backend::renderer::element::{AsRenderElements, Element, Id};
use smithay::backend::renderer::Offscreen;
use smithay::backend::renderer::{element::RenderElement, Frame, ImportAll, Renderer, Texture};
use smithay::backend::renderer::{
    gles::{GlesFrame, GlesRenderbuffer, GlesTarget},
    Color32F,
};

use crate::Dockland;

fn render_window_to_texture(renderer: &mut GlesRenderer, window: &Window) -> Result<GlesTexture> {
    let win_box = window.bbox();
    let win_geo = window.geometry();
    let win_size: Size<i32, Physical> = win_box.size.to_physical_precise_round(Scale::from(1.0));
    let buf_size = win_box.size.to_buffer(Scale::from(1), Transform::Normal);

    // Create an offscreen framebuffer/textur
    let mut offscreen: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, buf_size)?;

    let damage = Rectangle::from_size(win_size);
    let offset = Point::from((-win_geo.loc.x, -win_geo.loc.y));
    let elements = window.render_elements::<WaylandSurfaceRenderElement<GlesRenderer>>(
        renderer,
        offset,
        Scale::from(1.0),
        1.0,
    );

    {
        // Bind the offscreen target and render into it
        let mut target = renderer.bind(&mut offscreen).unwrap();
        let mut frame = renderer.render(&mut target, win_size, Transform::Normal)?;

        frame.clear(Color32F::from([0.0, 0.0, 0.0, 0.0]), &[damage])?;

        // Draw the window's render elements into this buffer
        for element in &elements {
            let geo = element.geometry(Scale::from(1.0));
            let src = element.src();
            // println!("GEO: {:?}", geo);
            // println!("SRC: {:?}", src);
            element.draw(&mut frame, src, geo, &[damage], &[damage])?;
        }
        let _sync = frame.finish()?;
    }

    Ok(offscreen)
}

pub struct WindowElement {
    id: Id,
    texture: GlesTexture,
    shader: GlesTexProgram,
    geometry: Rectangle<i32, Logical>,
    time: f32,
}

impl Element for WindowElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        CommitCounter::default()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        // Source rect in the offscreen texture: starts at (0,0), size matches texture
        Rectangle::from_size(
            self.geometry
                .size
                .to_buffer(Scale::from(1), Transform::Normal),
        )
        .to_f64()
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry.to_physical_precise_round(scale)
    }
}

impl RenderElement<GlesRenderer> for WindowElement {
    fn draw(
        &self,
        frame: &mut GlesFrame,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        // Render texture with shader
        let geom = self.geometry(Scale::from(1.0));
        let w = geom.size.w;
        let h = geom.size.h;
        frame.render_texture_from_to(
            &self.texture,
            src,
            dst,
            damage,
            opaque_regions,
            Transform::Normal,
            1.0,
            Some(&self.shader),
            &[
                Uniform::new("time", self.time),
                Uniform::new("size", (w as f32, h as f32)),
            ],
        )?;

        Ok(())
    }
}

impl Dockland {
    /// Render frame in dockland compositor
    pub fn render_frame(&mut self, qh: &QueueHandle<Dockland>) -> Result<()> {
        let backend = self.backend.as_mut().unwrap();

        // Render each window to its own offscreen texture
        let mut render_elements: Vec<WindowElement> = vec![];
        for win in self.space.elements_for_output(&backend.output) {
            let geo = self.space.element_geometry(win).unwrap();

            let texture = render_window_to_texture(&mut backend.renderer, &win)?;
            let element = WindowElement {
                id: Id::new(),
                geometry: geo,
                texture,
                shader: backend.window_shader.clone(),
                time: self.start_time.elapsed().as_secs_f32(),
            };
            render_elements.push(element);
        }

        // Bind the EGLSurface and composite the textured window elements
        {
            // GlesTarget::drop does not unbind the FBO after rendering a window
            // to a texture.
            //
            // Manually reset to FBO 0 so the render targets the EGLSurface when
            // rendering the window textures.
            //
            // It took me waaay to long figuring this out.
            backend.renderer.with_context(|gl| unsafe {
                gl.BindFramebuffer(ffi::FRAMEBUFFER, 0);
            })?;

            let mut target = backend.renderer.bind(&mut backend.render_surface)?;
            backend.damage_tracker.render_output(
                &mut backend.renderer,
                &mut target,
                0,
                &render_elements,
                [0.1, 0.1, 0.1, 0.9],
            )?;
        }

        // We damage the entire layer shell
        let damage = Rectangle::from_size(backend.size);
        backend.render_surface.swap_buffers(Some(&mut [damage]))?;

        let output = backend.output.clone();
        self.space.elements().for_each(|window| {
            window.send_frame(
                &output,
                self.start_time.elapsed(),
                Some(Duration::ZERO),
                |_, _| Some(output.clone()),
            )
        });

        self.space.refresh();
        self.popups.cleanup();
        let _ = self.display_handle.flush_clients();

        // Request next frame from host compositor
        backend
            .layer_surface
            .wl_surface()
            .frame(qh, backend.layer_surface.wl_surface().clone());

        backend.layer_surface.commit();
        Ok(())
    }
}
