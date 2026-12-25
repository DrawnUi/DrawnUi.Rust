// Weights 0 to 1: they blend while the time of day fades.
uniform float warmSky,sunsetSky;
uniform float overcast;
uniform float nightLevel;
void main(){
    vec3 ray=normalize(P-eye);
    vec3 sky=skyRadiance(ray);
    sky=mix(sky,mix(vec3(.68,.74,.81),vec3(.36,.43,.52),clamp(ray.y,0.,1.))+.11*(sky-.5),overcast);
    if(nightLevel>0.){
        sky*=vec3(.21,.30,.45)*(1.45-nightLevel);
        sky+=(1.-overcast)*vec3(.74,.83,1.)*(1.-smoothstep(.009,.012,length(ray-sun)));
    }
    if(airControl.x>0.){
        vec3 color=sunsetSky>=1.?coastSunsetSky(sky,ray,sun):warmSky>=1.?coastMorningSky(sky,ray,sun):pow(sky,vec3(2.2));
        if(warmSky>0.&&warmSky<1.)color=mix(color,coastMorningSky(sky,ray,sun),warmSky);
        if(sunsetSky>0.&&sunsetSky<1.)color=mix(color,coastSunsetSky(sky,ray,sun),sunsetSky);
        sky=pow(worldAtmosphere(color,eye,eye+ray*520.,sun),vec3(1./2.2));
    }
    outputColor=vec4(sky,1.);
}
