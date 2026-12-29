#version 330 core
// Ambient occlusion, smoothed over its 4 x 4 pattern in two passes, within one surface: .r = light
// reaching, .gb = distance along the view, .a = how much was averaged (0 = no surface).
in vec2 uv;
uniform sampler2D u_ao;
// Neighbours farther from the surface's plane than this are another one.
uniform float u_apart;
// (1, 0) along the rows, then (0, 1) along the columns of the first pass's result.
uniform vec2 u_dir;
uniform vec3 u_camera;
out vec4 o_color;
//!include world/ambient.sksl
void main(){
    ivec2 p=ivec2(gl_FragCoord.xy),last=textureSize(u_ao,0)-1,dir=ivec2(u_dir);
    bool columns=dir.y!=0;
    vec4 here=texelFetch(u_ao,p,0);
    if(here.a==0.){o_color=vec4(0.);return;}
    float eye=worldAmbientUnpack(here.gb,u_camera);
    vec4 a=texelFetch(u_ao,clamp(p-dir,ivec2(0),last),0),b=texelFetch(u_ao,clamp(p+dir,ivec2(0),last),0);
    // The surface's slope from the nearer neighbour: a road seen at a low angle is one surface.
    float back=a.a>0.?eye-worldAmbientUnpack(a.gb,u_camera):1e6,ahead=b.a>0.?worldAmbientUnpack(b.gb,u_camera)-eye:1e6;
    float slope=abs(back)<abs(ahead)?back:ahead;
    if(slope>=1e6)slope=0.;
    float apart=u_apart+eye*.01,sum=0.,weight=0.;
    for(int i=-2;i<2;i++){
        vec4 s=texelFetch(u_ao,clamp(p+dir*i,ivec2(0),last),0);
        float w=(s.a>0.?1.:0.)*worldAmbientSame(worldAmbientUnpack(s.gb,u_camera),eye+slope*float(i),apart)*(columns?s.a*4.:1.);
        sum+=s.r*w;
        weight+=w;
    }
    // A pixel alone at its depth is an edge: no shade.
    float shade=columns?(weight>2.5?sum/weight:1.):sum/max(weight,1e-6);
    o_color=vec4(shade,here.gb,columns?1.:max(weight*.25,.01));
}
