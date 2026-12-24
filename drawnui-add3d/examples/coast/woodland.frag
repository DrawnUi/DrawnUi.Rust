in vec3 P,N;
in vec2 UV;
in vec4 C,D;
uniform vec3 eye,sun,sunColor,skyLight,fogColor;
uniform vec2 fogRange;
uniform float plantKind,alphaCutoff;
uniform bool hasShadow;
uniform sampler2D baseMap;
out vec4 outputColor;
//!include world/atmosphere.glsl
void main(){
    vec4 texel=texture(baseMap,UV);
    if(texel.a<alphaCutoff)discard;
    if(sceneryCut(eye))discard;
    vec3 n=normalize(N);
    float lit=1.;
    if(hasShadow){
        vec3 q=(lightVP*vec4(P+n*shadowSettings.y,1.)).xyz*.5+.5;
        if(all(greaterThan(q,vec3(0)))&&all(lessThan(q,vec3(1))))
            lit=texture(shadowMap,vec3(q.xy,q.z-shadowSettings.x));
    }
    vec3 rgb=coastWood(texel.rgb,n,normalize(eye-P),sun,sunColor,skyLight,lit,
        (P.y-D.x)/D.y,D.z,plantKind,UV)*C.rgb;
    if(airControl.x>0.)rgb=worldAtmosphere(rgb,eye,P,sun);
    else rgb=mix(rgb,fogColor,smoothstep(fogRange.x,fogRange.y,length(P-eye)));
    outputColor=vec4(pow(max(rgb,vec3(0.)),vec3(1./2.2)),1.-min(.99,gl_FragCoord.w*3.));
}
