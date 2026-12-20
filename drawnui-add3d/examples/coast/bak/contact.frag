#version 330 core
in vec2 UV;
in vec4 C;
out vec4 outputColor;
void main(){
    // Rounded chassis footprint in metres. Tighten contact at tire patches.
    vec2 p=abs(UV-.5)*vec2(3.2,6.6);
    vec2 q=p-vec2(.66,1.88);
    float d=length(max(q,vec2(0.)))+min(max(q.x,q.y),0.)-.31;
    // Rear diffuser blocks skylight past bumper, even under stadium lights.
    // UV.y decreases toward rear. Keep front cutoff and wheel centers fixed.
    float rear=1.-smoothstep(.30,.48,UV.y);
    float body=.86*(1.-smoothstep(-.20,.49,d));
    float apron=(1.-smoothstep(.54,1.26,p.x))*(1.-smoothstep(2.10,3.16,p.y));
    body=max(body,.91*rear*apron);
    vec2 wheel=(p-vec2(.93,1.32))/vec2(.22,.34);
    float tires=.96*(1.-smoothstep(.32,1.38,length(wheel)));
    float a=C.a*max(tires,body);
    outputColor=vec4(vec3(.006,.009,.018)*a,a);
}
