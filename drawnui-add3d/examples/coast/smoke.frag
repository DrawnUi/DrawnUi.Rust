#version 330 core
in vec2 UV;
in vec4 D;
out vec4 outputColor;
float hash(vec2 p){
    vec3 q=fract(p.xyx*vec3(.1031,.103,.0973));
    q+=dot(q,q.yzx+33.33);
    return fract((q.x+q.y)*q.z);
}
float cloud(vec2 p){
    vec2 i=floor(p),f=fract(p);
    f=f*f*(3.-2.*f);
    return mix(mix(hash(i),hash(i+vec2(1,0)),f.x),
               mix(hash(i+vec2(0,1)),hash(i+1.),f.x),f.y);
}
void main(){
    vec2 p=UV*2.-1.;
    vec2 q=p*2.2+vec2(33.*D.z,-1.8*D.x);
    float mist=.58*cloud(q)+.29*cloud(q*2.6)+.13*cloud(q*6.1);
    float radial=1.-smoothstep(.02,1.,length(p)+.58*(.5-mist));
    float soot=smoothstep(0.,1.,D.y);
    float a=radial*smoothstep(.0,.06,D.x)*(1.-smoothstep(.13,1.,D.x));
    a*=D.w*(.32+.42*soot)*(.38+.94*mist);
    vec3 c=mix(vec3(.76,.77,.76),vec3(.096,.087,.085),soot)*(.72+.46*mist);
    outputColor=vec4(c*a,a);
}
