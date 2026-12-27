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
#ifdef PARTICLE_SHEET
uniform vec4 sheetGrid,sheetMotion;
uniform float sheetStart;
out vec4 cells;
out float frameMix;
#endif
out vec4 ink;
out vec2 st;
//!include world/particles.sksl
void main(){
    float t=instanceData.z>0.5 && instanceData.x>=0.0?instanceData.x:time;
    float id=float(gl_VertexID/4);
    float turns=t/accelLife.w+id*0.618034;
    float age=fract(turns);
    vec3 p=particlePosition(position,normal,accelLife.xyz,age*accelLife.w);
    vec3 center=(model*vec4(p,1.)).xyz;
    st=uv*2.-1.;
    vec2 halfWidth=vec2(1.,sizes.z)*mix(sizes.x,sizes.y,age)*.5;
    vec2 offset=halfWidth*st;
    float fade=particleFade(age);
#ifdef PARTICLE_SHEET
    float cycle=mod(floor(turns),1024.);
    float frame=age*sheetGrid.w*sheetGrid.z+sheetStart*particleRandom(id,cycle,.17)*sheetGrid.z;
    cells=particleCells(frame,sheetGrid.xyz,sheetStart>0.||sheetGrid.w!=1.);
    frameMix=fract(frame);
    offset=particleTurn(offset,sheetMotion.x*(particleRandom(id,cycle,.41)*2.-1.)
        +sheetMotion.y*(particleRandom(id,cycle,.73)*2.-1.)*age*accelLife.w);
    fade=particleEnds(age,sheetMotion.zw);
#endif
    vec3 corner=center+cameraRight*offset.x+cameraUp*offset.y;
    gl_Position=vp*vec4(corner,1.);
    ink=vec4(tint.rgb,tint.a*fade*(instanceData.z>0.5?instanceData.y:1.));
}