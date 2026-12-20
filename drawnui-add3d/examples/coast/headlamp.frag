in vec2 UV;
in vec3 P;
uniform vec3 eye,sun,fogColor;
uniform vec2 fogRange;
out vec4 outputColor;
//!include world/atmosphere.glsl
void main(){
    vec4 lamp=shakaLamp(UV,max(fwidth(UV),vec2(.0001)));
    vec3 c=pow(max(lamp.rgb,vec3(0.)),vec3(2.2));
    if(airControl.x>0.) c=worldAtmosphere(c,eye,P,sun);
    else if(fogRange.y>fogRange.x)c=mix(c,fogColor,smoothstep(fogRange.x,fogRange.y,distance(eye,P)));
    outputColor=vec4(pow(max(c,vec3(0.)),vec3(1./2.2))*lamp.a,lamp.a);
}
