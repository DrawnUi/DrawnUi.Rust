#version 330 core
in vec4 ink;
in vec2 st;
out vec4 frag;
//!include world/particles.sksl
void main(){float a=ink.a*particleCoverage(st);frag=vec4(ink.rgb*a,a);}