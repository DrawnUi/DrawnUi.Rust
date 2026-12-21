#version 330 core
layout(location=0) in vec3 position;
layout(location=8) in mat4 model;
uniform mat4 vp;
out vec3 P;
void main(){
    P=(model*vec4(position,1.)).xyz;
    gl_Position=(vp*vec4(P,1.)).xyww;
}
