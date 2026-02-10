use anyhow::Result;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexProgram, UniformName, UniformType};

pub fn compile_window_shader(renderer: &mut GlesRenderer) -> Result<GlesTexProgram> {
    let frag_src = include_str!("window.frag");
    let program = renderer.compile_custom_texture_shader(
        frag_src,
        &[
            UniformName::new("time", UniformType::_1f),
            UniformName::new("size", UniformType::_2f),
        ],
    )?;
    Ok(program)
}
