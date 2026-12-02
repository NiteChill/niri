#version 100

//_DEFINES_

#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif

// Liquid glass: one rounded-rect slab of glass over the captured backdrop.
//
// The slab's surface is flat in the middle and falls off over the bezel along a convex squircle,
// h(x) = (1 - (1 - x)^4)^(1/4) (x: 0 at the rim, 1 where the flat top starts). Each pixel is a
// ray looking straight down: it refracts into the glass at the surface (Snell's law, the normal
// from the profile's slope) and lands on the backdrop under the glass, inward of where it
// entered. The flat middle shows the backdrop as it is; the bezel shows it bent and stretched
// toward the rim. Each colour has its own index (dispersion). The steep rim reflects more and
// lets less through (Fresnel); what it reflects is a light on the `light_dir` side.

precision highp float;
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif
// The unblurred backdrop (texture unit 1).
uniform sampler2D tex_sharp;

uniform float alpha;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

uniform float niri_scale;
uniform vec2 geo_size;
uniform mat3 input_to_geo;
uniform mat3 geo_to_input;

// The slab: x, y, w, h in logical px of the geometry, and its corner radius.
uniform vec4 shape;
uniform float shape_radius;

// Already scaled to this shape's size.
uniform float thickness;
uniform float bezel;
uniform float ior;
uniform float dispersion;
uniform float specular;
// Where the light comes from, in the screen's plane (y down), unit length.
uniform vec2 light_dir;
uniform float frost;

vec4 postprocess(vec4 color);

// The backdrop at a point of the geometry (logical px): sharp and blurred mixed by frost. Fully
// frosted (the large panels) or fully clear, only the texture it shows is read: the branch is on a
// uniform, so it costs nothing and halves the reads of every tap.
vec3 backdrop(vec2 p) {
    vec2 uv = (geo_to_input * vec3(p / geo_size, 1.0)).xy;
    if (frost >= 1.0)
        return texture2D(tex, uv).rgb;
    if (frost <= 0.0)
        return texture2D(tex_sharp, uv).rgb;
    vec3 sharp = texture2D(tex_sharp, uv).rgb;
    vec3 blurred = texture2D(tex, uv).rgb;
    return mix(sharp, blurred, frost);
}

// Where a ray entering the glass at a surface point with normal `n` and height `h` lands,
// relative to its entry point, for a glass of index `eta_glass`.
vec2 land(vec3 n, float h, float eta_glass) {
    vec3 r = refract(vec3(0.0, 0.0, -1.0), n, 1.0 / eta_glass);
    return r.xy * (h / max(-r.z, 0.05));
}

void main() {
    vec2 p = (input_to_geo * vec3(v_coords, 1.0)).xy * geo_size;

    // Signed distance to the rounded rect (negative inside) and the outward normal.
    vec2 half_size = shape.zw * 0.5;
    vec2 center = shape.xy + half_size;
    float r = min(shape_radius, min(half_size.x, half_size.y));
    vec2 rel = p - center;
    vec2 q = abs(rel) - (half_size - r);
    float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;

    vec2 n2;
    if (q.x > 0.0 && q.y > 0.0) {
        n2 = normalize(q);
    } else if (q.x > q.y) {
        n2 = vec2(1.0, 0.0);
    } else {
        n2 = vec2(0.0, 1.0);
    }
    n2 *= sign(rel + vec2(1e-6));

    // Coverage: a one-device-pixel antialiased edge.
    float coverage = clamp(0.5 - d * niri_scale, 0.0, 1.0);
    if (coverage <= 0.0) {
        gl_FragColor = vec4(0.0);
        return;
    }

    // The profile: x from 0 at the rim to 1 at the flat top. The slope is infinite at the very
    // rim; starting half a device pixel in keeps it finite where the edge is antialiased.
    float b = max(min(bezel, min(half_size.x, half_size.y)), 0.001);
    float x = clamp((-d + 0.5 / niri_scale) / b, 0.0, 1.0);
    float u = 1.0 - x;
    float u4 = u * u * u * u;
    float inner = max(1.0 - u4, 1e-4);
    float height = thickness * pow(inner, 0.25);
    float slope = (thickness / b) * u * u * u * pow(inner, -0.75);

    // The surface normal leans outward along the bezel.
    vec3 n = normalize(vec3(n2 * slope, 1.0));

    vec3 color;
    if (x >= 1.0) {
        color = backdrop(p);
    } else if (dispersion > 0.0) {
        // A spectrum, red (lowest index) to blue: six wavelengths, each adding to the channels
        // it overlaps (raised cosines), so the fringes blend instead of three shifted copies.
        vec3 sum = vec3(0.0);
        vec3 weight = vec3(0.0);
        for (int i = 0; i < 6; i++) {
            float t = float(i) / 5.0;
            vec3 w = max(cos(3.14159265 * (t - vec3(0.0, 0.5, 1.0))), 0.0);
            sum += w * backdrop(p + land(n, height, ior + dispersion * (2.0 * t - 1.0)));
            weight += w;
        }
        color = sum / weight;
    } else {
        color = backdrop(p + land(n, height, ior));
    }

    // Fresnel (Schlick): at the steep rim a little more is reflected and less gets through. Only a
    // trace of it darkens: the full term turned the bezel's outer pixels into a dark ring wider
    // than Apple's whole rim (measured on Apple's renders: no dark band inside the edge).
    float f0 = (ior - 1.0) / (ior + 1.0);
    f0 *= f0;
    float fresnel = f0 + (1.0 - f0) * pow(1.0 - n.z, 5.0);
    color *= 1.0 - 0.15 * fresnel;

    // The light caught by the rim: a thin line at the very edge (the outer device pixel whole,
    // then 0.68 and 0.21 of it over the next two: Apple's top edge reads 0.94 / 0.59 / 0.12), brightest where the edge faces the light, a little less opposite
    // (light that crossed the slab), and still half as bright where it faces neither. Measured
    // on Apple's renders, as a share of the headroom left above the glass: top 0.94, bottom 0.84,
    // the ends 0.5, with the light straight above.
    float facing = dot(n2, light_dir);
    float inward = max(-d * niri_scale - 0.5, 0.0) / 1.6;
    float line = exp(-inward * inward);
    float glint = line * (0.5 + 0.45 * max(facing, 0.0) + 0.35 * max(-facing, 0.0));
    color += (1.0 - color) * clamp(specular * glint, 0.0, 1.0);

    vec4 result = postprocess(vec4(color, 1.0));
    result *= coverage * alpha;

#if defined(DEBUG_FLAGS)
    if (tint == 1.0)
        result = vec4(0.0, 0.2, 0.0, 0.2) + result * 0.8;
#endif

    gl_FragColor = result;
}
