#version 330 core
in vec3 P;
in vec4 C,D;
uniform vec3 eye;
uniform float beamCount;
out vec4 outputColor;
void main(){
    // March only between entry face and nearest exit plane, never below road.
    vec2 side=vec2(-D.w,D.z);
    vec2 q=P.xz-D.xy;
    vec3 p=vec3(dot(q,side),P.y-C.y-C.z*dot(q,D.zw),dot(q,D.zw));
    vec3 ray=normalize(P-eye);
    vec3 v=vec3(dot(ray.xz,side),ray.y-C.z*dot(ray.xz,D.zw),dot(ray.xz,D.zw));
    float reach=C.x;
    float extent=.9+.435*reach;
    vec3 edge=mix(vec3(-extent,0.,0.),vec3(extent,1.,reach),step(vec3(0.),v));
    vec3 exits=abs(edge-p)/max(abs(v),vec3(.00001));
    float stride=min(exits.x,min(exits.y,exits.z))/10.;
    float light=0.;
    for(int i=0;i<10;i++){
        vec3 s=p+v*((float(i)+.5)*stride);
        float d=s.z;
        float x=abs(s.x)-(.59+.045*d);
        vec2 r=vec2(x,(s.y-.555+.115*d))/vec2(.16+.39*d,.065+.105*d);
        float cone=1.-smoothstep(.28,1.,dot(r,r));
        float fade=1.-smoothstep(.35*reach,reach,d);
        light+=cone*fade/(1.+.16*d*d);
    }
    float haze=.19*C.a*(1.-exp(-light*stride*1.8))*step(.5,beamCount);
    outputColor=vec4(vec3(.81,.91,1.)*haze,0.);
}
