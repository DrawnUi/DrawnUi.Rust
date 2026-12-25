// Scenery pieces (graphics::Scenery): B = the piece's place and reach (node data w). Past its reach (times
// `sceneryReach`, 0 = no limit) a piece dissolves away; a negative reach is a far version that
// dissolves in over the same band, on the complementary pixels, so the switch never jumps. A far version
// that ends too carries its end reach as whole multiples of 2048 in that negative reach.
in vec4 B;
uniform float sceneryReach;
bool sceneryCut(vec3 eyePos){
    if(B.w==0.)return false;
    if(sceneryReach<=0.)return B.w<0.;
    float a=abs(B.w),e=B.w<0.?floor(a/2048.):0.;
    float r=(a-e*2048.)*sceneryReach,d=distance(B.xyz,eyePos);
    float f=clamp((d-r*.94)/(r*.06),0.,1.);
    float h=fract(52.9829189*fract(dot(gl_FragCoord.xy,vec2(.06711056,.00583715))));
    if(B.w>0.)return h<f;
    e*=sceneryReach;
    return h>=f||(e>0.&&h<clamp((d-e*.94)/(e*.06),0.,1.));
}
