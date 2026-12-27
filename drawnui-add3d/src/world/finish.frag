#version 330 core
uniform sampler2D imageColor,imageDepth,imageBloom;
uniform vec2 pixel,focus;
uniform vec3 balance,grade,clip,lens;
uniform int stage;
in vec2 uv;
out vec4 frag;
vec3 sourceColor(vec2 q){return texture(imageColor,q).rgb;}
float sourceDepth(vec2 q){return texture(imageDepth,q).r;}
vec3 bloomColor(vec2 q){return texture(imageBloom,q).rgb;}
uniform sampler2D volumeMap;
uniform vec2 volumeSize;
vec4 readVolume(vec2 q){return texture(volumeMap,q);}
//!include world/volume_composite.sksl
//!include world/finish.sksl
void main(){frag=vec4(finishWorld(uv),1.);}
