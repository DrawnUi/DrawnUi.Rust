#version 330 core
in vec2 UV;
in vec4 C;
in vec3 P;
uniform vec3 eye;
out vec4 outputColor;
void main(){
    float u=UV.x+.017*sin(UV.y*7.)+.012*sin(UV.y*2.3);
    float edges=smoothstep(0.,.16,u)*smoothstep(0.,.14,1.-u);
    float grooves=1.-.38*pow(max(0.,cos(25.*u)),5.);
    float grain=fract(sin(dot(floor(UV*vec2(23.,8.)),vec2(21.21,3.17)))*745.12);
    float fade=1.-smoothstep(27.,77.,distance(P,eye));
    float alpha=C.a*edges*grooves*(.74+.26*grain)*fade;
    outputColor=vec4(vec3(.036,.035,.042)*alpha,alpha);
}
