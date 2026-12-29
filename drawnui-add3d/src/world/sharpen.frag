#version 330 core
// The last pass of a frame, only with World3D::sharpen: reads the picture after finish and SMAA.
uniform sampler2D sourceTex,imageDepth;
uniform vec2 pixel,focus;
uniform vec3 clip,lens;
uniform float sharpen;
in vec2 uv;
out vec4 frag;
vec3 sourceColor(vec2 q){return texture(sourceTex,q).rgb;}
float sourceDepth(vec2 q){return texture(imageDepth,q).r;}
//!include world/eye_distance.sksl
//!include world/sharpen.sksl
void main(){frag=vec4(sharpenWorld(uv,sharpen),1.);}
