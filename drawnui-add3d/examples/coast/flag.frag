#version 330 core
uniform float sunPower;
in vec2 UV;
in vec4 C;
in vec3 P;
uniform vec3 eye,sun,fogColor;
uniform vec2 fogRange;
uniform bool scenery;
out vec4 outputColor;
void main(){
    vec3 n=normalize(cross(dFdx(P),dFdy(P)));
    float edge=min(min(UV.x,1.-UV.x),min(UV.y,1.-UV.y));
    vec2 aa=fwidth(UV);
    float band=1.-smoothstep(.132-aa.y,.132+aa.y,abs(UV.y-.5));
    vec3 fabric=mix(C.rgb,vec3(.89,.87,.78),band);
    float seam=1.-smoothstep(.012,.012+aa.x,edge);
    float grain=sin(UV.x*560.)*sin(UV.y*350.)*(1.-smoothstep(.002,.013,aa.y));
    float light=.42+sunPower*.4*abs(dot(n,sun))+.13*n.y+.075*grain;
    vec3 rgb=fabric*light*(1.-.32*seam);
    rgb=mix(rgb,fogColor,smoothstep(fogRange.x,fogRange.y,length(eye-P)));
    outputColor=vec4(pow(max(rgb,vec3(0.)),vec3(1./2.2)),1.);
    if(scenery)outputColor.a=1.-min(.99,gl_FragCoord.w*3.);
}
