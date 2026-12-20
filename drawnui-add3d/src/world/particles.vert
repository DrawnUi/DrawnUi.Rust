layout(location=0) in vec3 position;
layout(location=1) in vec3 normal;
layout(location=2) in vec2 uv;
layout(location=8) in mat4 model;
layout(location=12) in vec4 tint;
layout(location=13) in vec4 instanceData;
uniform mat4 vp;
uniform vec3 cameraRight,cameraUp,sizes;
uniform vec4 accelLife;
uniform float time;
out vec4 ink;
out vec2 st;
//!include world/particles.sksl
void main(){
    float t=instanceData.z>0.5 && instanceData.x>=0.0?instanceData.x:time;
    float age=fract(t/accelLife.w+float(gl_VertexID/4)*0.618034);
    vec3 p=particlePosition(position,normal,accelLife.xyz,age*accelLife.w);
    vec3 center=(model*vec4(p,1.)).xyz;
    st=uv*2.-1.;
    vec2 halfWidth=vec2(1.,sizes.z)*mix(sizes.x,sizes.y,age)*.5;
    vec3 corner=center+cameraRight*halfWidth.x*st.x+cameraUp*halfWidth.y*st.y;
    gl_Position=vp*vec4(corner,1.);
    ink=vec4(tint.rgb,tint.a*particleFade(age)*(instanceData.z>0.5?instanceData.y:1.));
}