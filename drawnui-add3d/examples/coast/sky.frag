#undef worldAtmosphere
uniform bool warmSky,sunsetSky;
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
        vec3 color=sunsetSky?coastSunsetSky(sky,ray,sun):!warmSky?pow(sky,vec3(2.2)):coastMorningSky(sky,ray,sun);
        vec3 lit=worldAtmosphere(color,eye,eye+ray*520.,sun);
        sky=pow(lit,vec3(1./2.2));
    }
    outputColor=vec4(sky,1.);
}
