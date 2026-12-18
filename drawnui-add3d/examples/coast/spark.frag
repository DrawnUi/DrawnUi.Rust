#version 330 core
in vec2 UV;
in vec4 D;
out vec4 outputColor;
void main(){
    vec2 p=UV*2.-1.;
    float r=dot(p,p);
    float heat=D.x;
    float core=exp(-25.*r);
    vec3 glow=mix(vec3(1.,.095,.006),vec3(1.,.48,.055),heat);
    vec3 c=glow*exp(-4.*r)+vec3(1.,.86,.48)*core*heat;
    outputColor=vec4(c*smoothstep(0.,.55,heat),0.);
}
