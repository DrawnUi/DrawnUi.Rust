#version 330 core
in vec2 UV;
in vec4 D;
uniform bool scenery;
out vec4 outputColor;
float line(vec2 p,vec2 a,vec2 b,float r){
 vec2 v=b-a;
 return 1.-smoothstep(r,r+.024,length(p-a-v*clamp(dot(p-a,v)/dot(v,v),0.,1.)));
}
void main(){
 vec2 p=UV;
 bool phone=D.x>.5;
 vec3 col=phone?vec3(.97,.31,.025):vec3(.02,.62,.37);
 float ink=0.;
 if(phone){
    ink=line(p,vec2(.25,.7),vec2(.36,.45),.083)+line(p,vec2(.36,.45),vec2(.68,.25),.083)
       +line(p,vec2(.25,.7),vec2(.38,.77),.106)+line(p,vec2(.68,.25),vec2(.76,.38),.106);
 }else{
    ink=line(p,vec2(.55,.76),vec2(.55,.76+0.001),.07)+line(p,vec2(.54,.60),vec2(.43,.40),.065)
       +line(p,vec2(.43,.40),vec2(.22,.22),.038)+line(p,vec2(.43,.40),vec2(.63,.20),.039)
       +line(p,vec2(.34,.59),vec2(.67,.56),.033)+line(p,vec2(.79,.18),vec2(.79,.84),.035);
 }
 if(max(abs(p.x-.5),abs(p.y-.5))>.46)ink=1.;
 outputColor=vec4(mix(col,vec3(.97),clamp(ink,0.,1.)),scenery?1.-min(.99,gl_FragCoord.w*3.):1.);
}
