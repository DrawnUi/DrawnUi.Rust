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
out vec3 bandColor;
out vec3 P;
out vec4 clothNormal;
void main(){
    float u=uv.x, h=uv.y;
    float phase=instanceData.x-time*5.3;
    float wave=phase+u*9.+h*1.45;
    float wrinkle=2.3*wave-h*4.+phase*.13;
    float ripple=wave*1.57+h*4.8-phase*.46;
    float fold=.14*sin(wave)+.041*sin(wrinkle)+.024*sin(ripple);
    vec3 q=position;
    q.z+=u*fold;
    q.x-=u*u*(.048+.016*cos(2.*wave));
    q.y+=u*(.047*sin(wave-.65)-.118)+.014*u*u*sin(23.*u+3.*phase+h*5.);
    // Smooth tangents follow folds in both directions, including nonuniform flag scale.
    vec3 slopes=cos(vec3(wave,wrinkle,ripple))*vec3(.14,.041,.024);
    float du=fold+u*dot(slopes,vec3(9.,20.7,14.13));
    float dh=u*dot(slopes,vec3(1.45,-.665,7.0765));
    vec3 warp=mat3(model)*vec3(1.,.423*u*cos(wave-.65)-.118,du);
    vec3 weft=mat3(model)*vec3(0.,1.,dh);
    clothNormal=vec4(normalize(cross(warp,weft)),fold*u);
    P=(model*vec4(q,1.)).xyz;
    UV=uv; C=tint; bandColor=instanceData.yzw;
    gl_Position=vp*vec4(P,1.);
}
