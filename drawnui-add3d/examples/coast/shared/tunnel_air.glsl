in vec3 P;
uniform vec3 eye,sun;
uniform float horizonLimit;
//!include world/atmosphere.glsl

// Tunnel art is authored in display space. Match road and car scattering
// in linear light, keeping interior colors exact when camera is sheltered.
vec3 tunnelAir(vec3 c){
    if(airControl.x<=0. || (airControl.y<=0. && horizonLimit<=0.))return c;
    vec3 rgb=pow(max(c,vec3(0.)),vec3(2.2));
    return pow(worldAtmosphere(rgb,eye,P,sun),vec3(1./2.2));
}
