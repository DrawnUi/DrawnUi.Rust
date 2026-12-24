// Scenery pieces (graphics::Scenery): B = the piece's place and reach (node data w). Past its reach (times
// `sceneryReach`, 0 = no limit) a piece dissolves away; a negative reach is a far version that
// dissolves in over the same band, on the complementary pixels, so the switch never jumps.
in vec4 B;
uniform float sceneryReach;
bool sceneryCut(vec3 eyePos){
    if(B.w==0.)return false;
    if(sceneryReach<=0.)return B.w<0.;
    float r=abs(B.w)*sceneryReach;
    float f=clamp((distance(B.xyz,eyePos)-r*.94)/(r*.06),0.,1.);
    float h=fract(52.9829189*fract(dot(gl_FragCoord.xy,vec2(.06711056,.00583715))));
    return B.w>0.?h<f:h>=f;
}
