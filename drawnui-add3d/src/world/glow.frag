#version 330 core
in vec2 UV;
in vec4 C;
out vec4 outputColor;
//!include world/lights.sksl
void main(){outputColor=vec4(C.rgb*C.a*worldGlow(UV),0.);}
