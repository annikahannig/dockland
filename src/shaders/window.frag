precision mediump float;

varying vec2 v_coords;
uniform vec2 size;
uniform float time;

uniform sampler2D tex;

void main() {
    vec2 uv = v_coords;
    vec2 xy = size * v_coords;

    /*
    if(xy.y < 65.0) {
        // gl_FragColor = vec4(0.0, 0.0, 0.0, 0.0); return;
        discard;
    }
    */

    /*
    // Scanline effect
    float scanline = sin((time * 0.01 + uv.y) * 800.0) * 0.04;

    // Slight chromatic aberration
    float r = texture2D(tex, uv + vec2(0.002, 0.0)).r;
    float g = texture2D(tex, uv).g;
    float b = texture2D(tex, uv - vec2(0.002, 0.0)).b;
    float a = texture2D(tex, uv).a;

    vec3 color = vec3(r, g, b) - scanline;

    // Vignette
    float dist = distance(uv, vec2(0.5));
    color *= 1.0 - (dist*2.0);
    gl_FragColor = vec4(color, a);
    */
    vec4 color = texture2D(tex, uv);
    float dist = distance(xy, vec2(150.0, 150.0));

    if (dist < 0.1) {
        color = vec4(1.0, 0.0, 0.0, 1.0);
    }

    gl_FragColor = color;
}
