// Smithay prepends the version line. A rounded-rect ring: the element is
// the frame, `width` the stroke, anti-aliased over one pixel. Everything is
// in physical pixels.

#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif

uniform float alpha;
#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

// Element size, set by Smithay.
uniform vec2 size;
varying vec2 v_coords;

// Premultiplied.
uniform vec4 color;
uniform float radius_outer;
uniform float radius_inner;
uniform float width;

float rounded_box(vec2 p, vec2 half_size, float radius) {
    vec2 q = abs(p) - half_size + vec2(radius);
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

void main() {
    vec2 half_size = size * 0.5;
    vec2 p = v_coords * size - half_size;
    float outer = rounded_box(p, half_size, radius_outer);
    float inner = rounded_box(p, max(half_size - vec2(width), vec2(0.0)), radius_inner);
    float coverage = clamp(0.5 - outer, 0.0, 1.0) * clamp(0.5 + inner, 0.0, 1.0);
    vec4 result = color * coverage * alpha;

#if defined(DEBUG_FLAGS)
    if (tint == 1.0)
        result = vec4(0.0, 0.2, 0.0, 0.2) + result * 0.8;
#endif

    gl_FragColor = result;
}
