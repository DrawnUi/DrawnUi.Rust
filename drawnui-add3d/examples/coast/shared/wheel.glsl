uniform float sunPower;
in vec4 A,C,D;
in vec3 N,P;
uniform vec3 sun,eye,fogColor;
uniform vec2 fogRange;
uniform vec4 lightBounds;
uniform sampler2D lightField;
out vec4 outputColor;
void main(){
#ifdef COAST_TUNED
    vec3 c=coastWheel(A,C,D,P.y);
#else
    vec3 c=coastWheel(A,C,D);
#endif
    vec4 pool=textureLod(lightField,(P.xz-lightBounds.xy)*lightBounds.zw,0.);
    c*=mix(pool.rgb*1.42,vec3(.54+.6*sunPower*max(0.,dot(normalize(N),sun))),pool.a);
    c=mix(c,fogColor,smoothstep(fogRange.x,fogRange.y,length(P-eye)));
    outputColor=vec4(pow(c,vec3(1./2.2)),1.);
}
