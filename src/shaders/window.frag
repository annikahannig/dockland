// post_process.frag
#version 100
precision mediump float;

varying vec2 v_tex_coords;
uniform sampler2D tex;
uniform float time;

void main() {
    vec2 uv = v_tex_coords;

    // Scanline effect
    float scanline = sin(uv.y * 800.0) * 0.04;

    // Slight chromatic aberration
    float r = texture2D(tex, uv + vec2(0.002, 0.0)).r;
    float g = texture2D(tex, uv).g;
    float b = texture2D(tex, uv - vec2(0.002, 0.0)).b;

    vec3 color = vec3(r, g, b) - scanline;

    // Vignette
    float dist = distance(uv, vec2(0.5));
    color *= 1.0 - dist * 0.5;

    gl_FragColor = vec4(color, 1.0);
}
