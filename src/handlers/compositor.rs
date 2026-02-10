use crate::{grabs::resize_grab, state::ClientState, Dockland};
use anyhow::Result;
use smithay::{
    backend::renderer::utils::on_commit_buffer_handler,
    delegate_compositor, delegate_shm,
    desktop::Window,
    reexports::wayland_server::{
        protocol::{wl_buffer, wl_surface::WlSurface},
        Client,
    },
    utils::{Logical, Point, Size},
    wayland::{
        buffer::BufferHandler,
        compositor::{
            get_parent, is_sync_subsurface, CompositorClientState, CompositorHandler,
            CompositorState,
        },
        shm::{ShmHandler, ShmState},
    },
};

use super::xdg_shell;

pub struct WindowData {
    pub initial_height: i32,
    pub initial_width: i32,
}

impl Dockland {
    fn position_tiled(&mut self) -> Result<()> {
        let output = self.space.outputs().next().unwrap();
        let output_geo = self.space.output_geometry(output).unwrap();

        let windows: Vec<_> = self.space.elements().cloned().collect();
        let count = windows.len() as i32;
        if count == 0 {
            return Ok(()); // nothing to do
        }

        // Tile windows vertically
        let max_x = output_geo.size.w;
        let max_y = output_geo.size.h;
        let max_tile_width = max_x;
        let max_tile_height = max_y / (count + 1);

        let pos_x = output_geo.loc.x;
        let mut pos_y = output_geo.loc.y;

        for win in windows {
            let geo = win.geometry();
            let size = geo.size;
            if size.w == 0 && size.h == 0 {
                continue; // not intialized yet
            }

            let win_state = win.user_data().get_or_insert(|| WindowData {
                initial_height: size.h,
                initial_width: size.w,
            });

            let mut height = win_state.initial_height;
            if height > max_tile_height {
                height = max_tile_height;
            }
            let width = max_tile_width;

            if let Some(toplevel) = win.toplevel() {
                toplevel.with_pending_state(|state| {
                    state.size = Some(Size::from((width, height)));
                });
                toplevel.send_configure();
            }

            self.space.map_element(win, (pos_x, pos_y), false);
            pos_y += height;
        }

        /*
        let layout = windows
            .into_iter()
            .enumerate()
            .map(|(i, win)| {
                let win_geo = win.geometry();
                println!("HEIGHT: {:?}", win_geo.size);

                let x = output_geo.loc.x;
                let y = output_geo.loc.y + (i as i32) * tile_height;

                // Resize window to fit its tile
                if let Some(toplevel) = win.toplevel() {
                    toplevel.with_pending_state(|state| {
                        // state.size = Some(Size::from((tile_width, tile_height)));
                    });
                    toplevel.send_configure();
                }

                (win, Point::from((x, y)))
            })
            .collect();

        for (window, pos) in layout {
            self.space.map_element(window, pos, false);
        }
        */

        Ok(())
    }
}
impl CompositorHandler for Dockland {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client.get_data::<ClientState>().unwrap().compositor_state
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);

        self.position_tiled().unwrap();

        if !is_sync_subsurface(surface) {
            let mut root = surface.clone();
            while let Some(parent) = get_parent(&root) {
                root = parent;
            }
            if let Some(window) = self
                .space
                .elements()
                .find(|w| w.toplevel().unwrap().wl_surface() == &root)
            {
                window.on_commit();
            }
        };

        xdg_shell::handle_commit(&mut self.popups, &self.space, surface);
        resize_grab::handle_commit(&mut self.space, surface);
    }
}

impl BufferHandler for Dockland {
    fn buffer_destroyed(&mut self, _buffer: &wl_buffer::WlBuffer) {}
}

impl ShmHandler for Dockland {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}

delegate_compositor!(Dockland);
delegate_shm!(Dockland);
