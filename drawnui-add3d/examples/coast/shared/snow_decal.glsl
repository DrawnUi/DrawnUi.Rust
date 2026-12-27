
// Define after sampler uniforms so offline translation can split bindings.
vec4 materialDecal(vec2 uv, vec4 ink){
    vec2 scale=detailParams.xy;
    float grain=movingSample(detailMap,uv*scale,uvMotion*scale).g;
    float paint=smoothstep(.15,.65,texture(baseMap,uv).r);
    vec3 packedColor=vec3(mix(.61,.86,paint))+vec3(0.,.012,.031);
    vec3 cover=texture(decalMap,uv*wearRepeat).rgb;
    return vec4(packedColor*cover*2.*clamp(grain*1.55+.57,.24,2.4),snowBlend);
}
