in vec2 UV;
in vec3 P;
in vec4 C,D;
uniform vec3 eye,sun,fogColor;
uniform vec2 fogRange;
out vec4 outputColor;
//!include world/atmosphere.glsl
void main(){
    vec2 pixel=max(fwidth(UV),vec2(.0001));
    float beam=clamp(D.x,0.,1.);
    float alpha;
    vec3 c;
    if(UV.x<-.5){
        // Fade only main emitter. Reflective lens remains visible underneath.
        alpha=mix(1.,beam,UV.y);
        c=C.rgb;
    }else{
        vec4 lamp=shakaLamp(UV,pixel,beam);
        alpha=lamp.a;
        c=pow(max(lamp.rgb,vec3(0.)),vec3(2.2));
    }
    if(airControl.x>0.) c=worldAtmosphere(c,eye,P,sun);
    else if(fogRange.y>fogRange.x)c=mix(c,fogColor,smoothstep(fogRange.x,fogRange.y,distance(eye,P)));
    outputColor=vec4(pow(max(c,vec3(0.)),vec3(1./2.2))*alpha,alpha);
}
