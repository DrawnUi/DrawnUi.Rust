uniform float sunPower;
in vec2 UV;
in vec4 C;
in vec3 P,N;
uniform sampler2D baseMap;
uniform vec3 eye,sun,sunColor,fogColor;
uniform samplerCube environmentMap;
uniform float alphaCutoff;
uniform bool scenery;
out vec4 outputColor;
//!include world/atmosphere.glsl
uniform float nightLevel;
void main(){
    vec4 texel=texture(baseMap,UV);
    if(texel.a<alphaCutoff) discard;
    if(sceneryCut(eye))discard;
    vec3 color=texel.rgb*C.rgb;
    float lit=max(dot(normalize(N),sun),0.);
    float tips=UV.x<.06?.47:.31+.81*UV.y;
    vec3 rgb=color*tips*(vec3(.37,.45,.52)+vec3(.81,.78,.56)*sunPower*lit);
    float d=distance(P,eye);
    // Vary waxy needle highlights with bough angle and filtered needle texture.
    if(UV.x>.06 && d<100.){
        vec3 view=normalize(eye-P);
        vec3 n=normalize(N+vec3(.13*sin(19.*UV.x),.2*(texel.g-.3),.13*cos(18.*UV.y)));
        float facing=abs(dot(n,view));
        float shine=pow(max(0.,dot(n,normalize(view+sun))),24.);
        float wax=smoothstep(.05,.44,texel.g)*(.18+.82*UV.y)*(1.-smoothstep(48.,100.,d));
        vec3 reflected=textureLod(environmentMap,reflect(-view,n),4.).rgb;
        rgb+=wax*(sunColor*shine*.19*lit+min(reflected,vec3(1.))*vec3(.019,.032,.04)*(1.-facing));
    }
    vec3 haze=mix(vec3(.16,.29,.45),vec3(.32,.46,.63),smoothstep(115.,320.,d));
    rgb*=1.-.91*nightLevel;
    if(airControl.x>0.)rgb=worldAtmosphere(rgb*vec3(.76,.67,.56),eye,P,sun);
    else rgb=mix(rgb,haze,smoothstep(75.,515.,d)*.39);
    outputColor=vec4(pow(rgb,vec3(1./2.2)),1.);
    if(scenery)outputColor.a=1.-min(.99,gl_FragCoord.w*3.);
}
