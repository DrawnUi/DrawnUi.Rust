#version 330 core
// standard.vert plus B for scenery.glsl: the node's place and its reach (node data w).
layout(location=0) in vec3 position;
layout(location=1) in vec3 normal;
layout(location=2) in vec2 uv;
layout(location=3) in vec4 color;
layout(location=4) in vec4 attribute0;
layout(location=8) in mat4 model;
layout(location=12) in vec4 tint;
layout(location=13) in vec4 instanceData;
uniform mat4 vp;
uniform vec3 cameraRight, cameraUp;
uniform bool billboard,instanceUV;
out vec3 P,N;
out vec2 UV;
out vec4 C,D,A,B;
void main(){
    vec4 point=model*vec4(position,1.);
    if(billboard) {
        point=model[3]+vec4(cameraRight*length(model[0].xyz)*position.x
                        +cameraUp*length(model[1].xyz)*position.y,0.);
        N=cross(cameraRight,cameraUp);
    } else {
        N=transpose(inverse(mat3(model)))*normal;
    }
    P=point.xyz; UV=instanceUV ? uv*instanceData.zw+instanceData.xy : uv; C=color*tint; D=instanceData; A=attribute0; B=vec4(model[3].xyz,instanceData.w);
    gl_Position=vp*point;
}
