in vec2 UV;
in vec4 C;
in vec3 P,N;
uniform sampler2D baseMap;
uniform vec3 eye,sun,sunColor,fogColor;
uniform float alphaCutoff;
uniform vec2 fogRange;
uniform bool scenery;
out vec4 outputColor;
//!include world/atmosphere.glsl
uniform float nightLevel;
void main(){
    vec4 needles=texture(baseMap,UV);
    if(needles.a<alphaCutoff)discard;
    if(sceneryCut(eye))discard;
    // Card edges are coverage, never translucent after alpha testing.
    vec3 rgb=needles.rgb*C.rgb*(.52+.66*UV.y);
    // Approximate rounded crown normals on distant crossed planes.
    vec3 view=normalize(eye-P);
    vec3 side=normalize(cross(vec3(0.,1.,0.),N));
    vec3 n=normalize(N*sign(dot(N,view))+side*(UV.x-.5)*2.+vec3(0.,UV.y,.0));
    float sheen=pow(max(dot(n,normalize(view+sun)),0.),12.);
    rgb+=sunColor*.038*sheen*UV.y*smoothstep(.06,.5,needles.g)*max(0.,dot(n,sun));
    float mist=smoothstep(75.,515.,length(P-eye))*.39;
    rgb*=1.-.91*nightLevel;
    if(airControl.x>0.)rgb=worldAtmosphere(rgb*vec3(.76,.67,.56),eye,P,sun);
    else rgb=mix(rgb,mix(vec3(.16,.29,.45),vec3(.32,.46,.63),smoothstep(115.,320.,length(P-eye))),mist);
    outputColor=vec4(pow(rgb,vec3(1./2.2)),1.);
    if(scenery)outputColor.a=1.-min(.99,gl_FragCoord.w*3.);
}
