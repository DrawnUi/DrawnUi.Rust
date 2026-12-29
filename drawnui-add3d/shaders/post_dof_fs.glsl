#version 300 es
precision highp float;
in vec2 v_uv;
// The scene as drawn (premultiplied, full size).
uniform sampler2D u_scene;
out vec4 o_color;
//!include dof.glsl

// Depth of field at half size: the scene gathered over a golden-angle disc as wide as this pixel's
// blur circle. A tap counts as far as its own circle reaches back to this pixel, so a sharp subject
// does not smear over the blurred background behind it.
// ponytail: a blurred foreground edge over a sharp background stays hard; dilate the near circles
// over neighbouring tiles (as motion blur's tiles do) when that shows.
void main() {
    vec2 px = 1.0 / vec2(textureSize(u_scene, 0));
    float coc = dui_coc(v_uv);
    vec4 sum = texture(u_scene, v_uv);
    float weight = 1.0;
    float radius = 0.5 * coc;
    if (radius > 0.5) {
        for (int i = 1; i < 24; i++) {
            float r = radius * sqrt(float(i) / 23.0);
            float a = float(i) * 2.39996323;
            vec2 at = v_uv + vec2(cos(a), sin(a)) * r * px;
            float reach = 0.5 * dui_coc(at);
            float w = clamp(reach - r + 1.0, 0.0, 1.0);
            sum += texture(u_scene, at) * w;
            weight += w;
        }
    }
    o_color = sum / weight;
}
