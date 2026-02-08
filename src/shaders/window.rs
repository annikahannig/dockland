use smithay::backend::renderer::gles::ffi as gl;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};

pub struct WindowShader {
    program: gl::types::GLuint,
    tex_uniform: gl::types::GLint,
    time_uniform: gl::types::GLint,
}

impl WindowShader {
    pub fn new(renderer: &mut GlesRenderer) -> Self {
        renderer
            .with_context(|gl| {
                let vert_src = include_str!("window.vert");
                let frag_src = include_str!("window.frag");

                let program = unsafe {
                    let prog = compile_shader_program(gl, vert_src, frag_src);
                    let tex_uniform = gl.GetUniformLocation(prog, b"tex\0".as_ptr() as *const _);
                    let time_uniform = gl.GetUniformLocation(prog, b"time\0".as_ptr() as *const _);
                    Self {
                        program: prog,
                        tex_uniform,
                        time_uniform,
                    }
                };
                program
            })
            .unwrap()
    }
}
