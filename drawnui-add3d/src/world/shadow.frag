#version 330 core
in vec2 UV;
in vec4 C;
uniform float alphaCutoff;
uniform bool hasBase;
uniform sampler2D baseMap;
uniform vec4 baseColor;
void main(){
    if(alphaCutoff>0. && C.a*baseColor.a*(hasBase?texture(baseMap,UV).a:1.)<alphaCutoff) discard;
}
