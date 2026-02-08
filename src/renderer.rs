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
            gles::{GlesError, GlesRenderer, GlesTexture},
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

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::{AsRenderElements, Element, Id};
use smithay::backend::renderer::Offscreen;
use smithay::backend::renderer::{element::RenderElement, Frame, ImportAll, Renderer, Texture};
use smithay::backend::renderer::{
    gles::{GlesFrame, GlesRenderbuffer, GlesTarget},
    Color32F,
};

use crate::Dockland;

fn render_window_to_texture(
    renderer: &mut GlesRenderer,
    window: &Window,
    size: Size<i32, Logical>,
) -> Result<GlesTexture> {
    let phy_size: Size<i32, Physical> = size.to_physical_precise_round(Scale::from(1.0));
    let buf_size = size.to_buffer(Scale::from(1), Transform::Normal);
    // Create an offscreen framebuffer/textur
    let mut offscreen: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, buf_size)?;
    let damage = Rectangle::from_size(phy_size);

    {
        // Bind the offscreen target and render into it
        let mut target = renderer.bind(&mut offscreen).unwrap();
        let elements = window.render_elements::<WaylandSurfaceRenderElement<GlesRenderer>>(
            renderer,
            Point::from((0, 0)),
            Scale::from(1.0),
            1.0,
        );

        let mut frame = renderer.render(&mut target, phy_size, Transform::Normal)?;
        frame.clear(Color32F::from([0.0, 0.0, 0.0, 0.0]), &[damage])?;

        // Draw the window's render elements into this buffer
        for element in &elements {
            element.draw(
                &mut frame,
                element.src(),
                element.geometry(Scale::from(1.0)),
                &[damage],
                &[damage],
            )?;
        }
        let _ = frame.finish()?;
    }

    Ok(offscreen)
}

pub struct WindowElement {
    id: Id,
    texture: GlesTexture,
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
        Rectangle::new(Point::new(0.0, 0.0), Size::new(100.0, 150.0))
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
        // frame.draw_solid(dst, damage, Color32F::from([0.23, 0.0, 0.24, 0.74]))?;
        //
        frame.render_texture_from_to(
            &self.texture,
            src,
            dst,
            damage,
            opaque_regions,
            Transform::Normal,
            1.0,
        )?;

        Ok(())
    }
}

impl Dockland {
    /// Render frame in dockland compositor
    pub fn render_frame(&mut self, qh: &QueueHandle<Dockland>) -> Result<()> {
        let backend = self.backend.as_mut().unwrap();

        /*

        let space_elements =
            self.space
                .render_elements_for_output(&mut backend.renderer, &backend.output, 1.0)?;
        */

        // We damage the entire layer shell
        let phy_size: Size<i32, Physical> = (backend.width as i32, backend.height as i32).into();
        let damage = Rectangle::from_size(phy_size);

        /*
        let win_size: Size<i32, Logical> = (480, 240).into();
        let win_pos: Point<i32, Logical> = (200, 200).into();
        let win_geo = Rectangle::new(win_pos, win_size);
        let render_elements = vec![WindowElement {
            id: Id::new(),
            geometry: win_geo,
            time: self.start_time.elapsed().as_secs_f32(),
        }];

        {
            let mut target = backend.renderer.bind(&mut backend.render_surface)?;
            backend.damage_tracker.render_output(
                &mut backend.renderer,
                &mut target,
                0,
                &render_elements,
                [0.1, 0.1, 0.1, 0.9],
            )?;
        }
        */
        let render_elements: Vec<WindowElement> = self
            .space
            .elements()
            .map(|win| {
                let geo = self.space.element_geometry(win).unwrap();
                let texture =
                    render_window_to_texture(&mut backend.renderer, &win, geo.size).unwrap();

                WindowElement {
                    id: Id::new(),
                    geometry: geo,
                    texture: texture,
                    time: self.start_time.elapsed().as_secs_f32(),
                }
            })
            .collect();

        {
            let mut target = backend.renderer.bind(&mut backend.render_surface)?;
            backend.damage_tracker.render_output(
                &mut backend.renderer,
                &mut target,
                0,
                &render_elements,
                [0.1, 0.1, 0.1, 0.9],
            )?;
        }

        backend
            .render_surface
            .swap_buffers(Some(&mut [damage]))
            .unwrap();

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
