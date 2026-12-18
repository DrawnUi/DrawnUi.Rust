#version 330 core
layout(location=0) in vec3 position;
layout(location=2) in vec2 uv;
layout(location=8) in mat4 model;
layout(location=12) in vec4 tint;
layout(location=13) in vec4 instanceData;
uniform mat4 vp;
uniform float time;
out vec2 UV;
out vec4 C;
out vec3 P;
void main(){
    float u=uv.x, h=uv.y;
    float phase=instanceData.x-time*5.3;
    float wave=phase+u*9.+h*1.45;
    float fold=sin(wave)*.16+sin(2.3*wave-h*4.+phase*.13)*.052;
    vec3 q=position;
    q.z+=u*fold;
    q.x-=u*u*(.038+.023*cos(2.*wave));
    q.y+=u*(.044*sin(wave-.65)-.086)+.015*u*u*sin(23.*u+3.*phase+h*5.);
    P=(model*vec4(q,1.)).xyz;
    UV=uv; C=tint;
    gl_Position=vp*vec4(P,1.);
}
