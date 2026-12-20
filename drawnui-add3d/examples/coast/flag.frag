uniform float sunPower;
in vec2 UV;
in vec4 C;
in vec3 bandColor;
in vec3 P;
in vec4 clothNormal;
uniform vec3 eye,sun,fogColor;
uniform vec2 fogRange;
uniform bool scenery;
out vec4 outputColor;
//!include world/atmosphere.glsl
uniform float nightLevel;
void main(){
    vec2 aa=max(fwidth(UV),vec2(.00001));
    float band=1.-smoothstep(.132-aa.y,.132+aa.y,abs(UV.y-.5));
    vec3 fabric=mix(C.rgb,bandColor,band);
    vec3 rgb=coastCloth(fabric,UV,aa,clothNormal,normalize(eye-P),sun,sunPower);
    rgb*=1.-.91*nightLevel;
    if(airControl.x>0.)rgb=worldAtmosphere(rgb,eye,P,sun);
    else rgb=mix(rgb,fogColor,smoothstep(fogRange.x,fogRange.y,length(eye-P)));
    outputColor=vec4(pow(max(rgb,vec3(0.)),vec3(1./2.2)),1.);
    if(scenery)outputColor.a=1.-min(.99,gl_FragCoord.w*3.);
}
