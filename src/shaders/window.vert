#version 100

attribute vec2 a_position;
varying vec2 v_tex_coords;

void main() {
    // Flip Y because offscreen FBO has flipped coords
    v_tex_coords = vec2(
        a_position.x * 0.5 + 0.5,
        1.0 - (a_position.y * 0.5 + 0.5)
    );
    gl_Position = vec4(a_position, 0.0, 1.0);
}
