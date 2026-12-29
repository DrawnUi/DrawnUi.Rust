#version 330 core
in vec4 ink;
in vec2 st,impact;
out vec4 frag;
//!include world/rain.sksl
void main(){
    float opacity=ink.a*rainMask(st,impact.x,impact.y);
    frag=vec4(ink.rgb*opacity,opacity);
}