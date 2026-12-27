#version 330 core
layout(location=0) in vec3 position;
layout(location=1) in vec3 normal;
layout(location=2) in vec2 uv;
layout(location=3) in vec4 color;
layout(location=4) in vec4 attribute0;
layout(location=8) in mat4 model;
layout(location=12) in vec4 tint;
layout(location=13) in vec4 instanceData;
uniform mat4 vp;
uniform bool instanceUV;
out vec3 P,N;
out vec2 UV;
out vec4 C,D,A;
void main(){
    // Quadratic deflection vanishes at both support posts. Move end plates with blade.
    float x=position.x;
    float bow=(x*x-.61*.61)/.67;
    float amplitude=instanceData.z+x*instanceData.w;
    float slope=2.*x/.67*amplitude+bow*instanceData.w;
    vec3 p=position;
    p.y+=bow*amplitude;
    P=(model*vec4(p,1.)).xyz;
    N=mat3(model)*vec3(normal.x-slope*normal.y,normal.yz);
    // Each atlas origin is 0 or .5. Keep deposits below .25 in unused
    // fractional range so spoiler flex can still use both remaining channels.
    vec2 atlas=floor(instanceData.xy*2.)*.5;
    UV=instanceUV ? uv*.5+atlas : uv;
    C=color*tint;
    D=vec4(atlas,(instanceData.xy-atlas)*4.);
    A=vec4(position.yz,attribute0.z,position.x);
    gl_Position=vp*vec4(P,1.);
}
