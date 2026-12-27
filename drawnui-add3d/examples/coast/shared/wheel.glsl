uniform float sunPower;
uniform samplerCube environmentMap;
in vec4 A,C,D;
in vec2 UV;
in vec3 N,P;
uniform vec3 sun,eye,fogColor;
uniform vec2 fogRange;
uniform vec4 lightBounds;
uniform sampler2D lightField;
out vec4 outputColor;
//!include world/atmosphere.glsl
void main(){
    float chrome;
#ifdef COAST_TUNED
    vec3 c=coastWheel(UV.x,A,C,D,P.y,chrome);
#else
    vec3 c=coastWheel(UV.x,A,C,D,chrome);
#endif
    vec4 pool=textureLod(lightField,(P.xz-lightBounds.xy)*lightBounds.zw,0.);
    c*=mix(pool.rgb*1.42,vec3(.54+.6*sunPower*max(0.,dot(normalize(N),sun))),pool.a);
    if(chrome>0.){
        vec3 n=normalize(N);
        vec3 ray=reflect(normalize(P-eye),n);
        vec3 env=textureLod(environmentMap,ray,.10).rgb;
        vec3 lamps=localReflection(P,ray,.115,vec3(.87),lightBounds,env);
        c=mix(c,rimChrome(env,lamps,pool,n,P.y),chrome);
    }
    if(airControl.x>0.)c=worldAtmosphere(c,eye,P,sun);
    else c=mix(c,fogColor,smoothstep(fogRange.x,fogRange.y,length(P-eye)));
    outputColor=vec4(pow(c,vec3(1./2.2)),1.);
}
