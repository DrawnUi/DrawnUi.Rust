#version 330 core
uniform float sunPower;
in vec4 A,C,D;
in vec3 N,P;
uniform vec3 sun,eye,fogColor;
uniform vec2 fogRange;
uniform vec4 lightBounds;
uniform sampler2D lightField;
out vec4 outputColor;
//!include world/atmosphere.glsl
void main(){
    float r=length(A.xy);
    float a=atan(A.y,A.x);
    float spokes=0.,stripe=0.;
    // Integrate identical spokes over shutter to suppress wagon-wheel aliasing.
    for(int i=-5;i<=5;i++){
        float phase=a+float(i)*D.x*.1;
        spokes+=smoothstep(.30,.52,cos(phase*7.+r*3.))/11.;
        stripe+=smoothstep(.90,.95,cos(phase))/11.;
    }
    vec3 c=C.rgb;
    if(r<.254)c=r<.057?vec3(.024):mix(vec3(.019,.025,.04),vec3(.65,.72,.77),spokes);
    if(r>.286&&r<.316)c+=vec3(.94,.59,.04)*stripe;
    vec4 pool=textureLod(lightField,(P.xz-lightBounds.xy)*lightBounds.zw,0.);
    c*=mix(pool.rgb*1.42,vec3(.54+.6*sunPower*max(0.,dot(normalize(N),sun))),pool.a);
    if(airControl.x>0.)c=worldAtmosphere(c,eye,P,sun);
    else c=mix(c,fogColor,smoothstep(fogRange.x,fogRange.y,length(P-eye)));
    outputColor=vec4(pow(c,vec3(1./2.2)),1.);
}
