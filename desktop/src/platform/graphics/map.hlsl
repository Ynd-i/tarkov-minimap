// Fills get their smooth edges from the multisampled target. Lines know how far
// each pixel is from their center and fade out over the last pixel.
cbuffer View : register(b0) {
    // From units of the drawing to pixels: x = a x + c y + e, y = b x + d y + f.
    float4 abcd;
    float2 ef;
    float2 size;
    float3 background;
    float opacity;
};

struct Corner {
    float2 at : AT;
    float2 outward : OUTWARD;
    float halfWidth : HALF_WIDTH;
    float side : SIDE;
    float4 color : COLOR;
};

struct Shade {
    float4 at : SV_Position;
    float4 color : COLOR;
    // How far the pixel is from the center of the line, and where the line ends.
    float2 distances : DISTANCES;
};

float2 turned(float2 v) {
    return abcd.xy * v.x + abcd.zw * v.y;
}

Shade corner(Corner v) {
    Shade s;
    s.color = float4(lerp(background, v.color.rgb, opacity), v.color.a);
    s.distances = float2(0, 1);
    float2 at = turned(v.at) + ef;
    if (v.halfWidth > 0) {
        float scale = sqrt(abs(abcd.x * abcd.w - abcd.y * abcd.z));
        float pixels = v.halfWidth * scale;
        // A line is never thinner than a pixel. It gets paler instead.
        float edge = max(pixels, 0.5) + 0.5;
        s.color.a *= min(pixels / 0.5, 1);
        s.distances = float2(v.side * edge, edge);
        at += turned(v.outward) / scale * edge;
    }
    s.at = float4(at / size * float2(2, -2) + float2(-1, 1), 0, 1);
    return s;
}

float4 pixel(Shade s) : SV_Target {
    s.color.a *= saturate(s.distances.y - abs(s.distances.x));
    return s.color;
}
