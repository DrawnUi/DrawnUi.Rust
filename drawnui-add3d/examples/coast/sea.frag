uniform float time;
uniform mat4 vp;
uniform bool hasPlanar;
uniform sampler2D waveMap,planarMap;
vec2 slope(vec2 uv){return texture(waveMap,uv).rg*2.-1.;}
// Weights 0 to 1: they blend while the time of day fades.
uniform float warmSky,sunsetSky;
uniform float overcast;
uniform float nightLevel;
void main(){
    vec3 view=normalize(eye-P);
    float dist=distance(eye,P);
    // Bend ripple coordinates with non-periodic currents, keeping small wavelengths.
    // Keep phase speeds in cycles per second as ripple wavelengths shrink.
    vec2 p=P.xz;
    vec2 drift=vec2(noise(p*.117+time*.028),noise(p*.081-23.-time*.017))-.5;
    vec2 q=p+drift*2.65;
    mat2 wind=mat2(.843,.538,-.538,.843);
    vec2 a=slope(wind*q/10.+vec2(.018,-.033)*time);
    vec2 b=slope(transpose(wind)*(p-drift*1.84)/7.31+vec2(-.026,-.045)*time);
    vec2 wave=mix(a,b,.5+drift.x*.84)*1.2;
    wave+=.62*slope(q/3.91+vec2(-.023,-.049)*time+.018*wave);
    wave+=.32*slope(wind*(p-drift)/1.63+vec2(.041,-.068)*time);
    wave*=1.-.83*smoothstep(32.,115.,dist);
    vec3 n=normalize(vec3(wave.x*.091,1.,wave.y*.084));
    vec3 r=reflect(-view,n);
    r.y=abs(r.y);
    vec3 sky=skyRadiance(r);
    sky=mix(sky,mix(vec3(.68,.74,.81),vec3(.36,.43,.52),clamp(r.y,0.,1.))+.11*(sky-.5),overcast);
    vec3 plain=sky;
    if(warmSky>0.)sky=mix(plain,pow(coastMorningSky(plain,r,sun),vec3(1./2.2)),warmSky);
    if(sunsetSky>0.)sky=mix(sky,pow(coastSunsetSky(plain,r,sun),vec3(1./2.2)),sunsetSky);
    vec4 clip=vp*vec4(P,1.);
    vec2 screen=clip.xy/clip.w*.5+.5;
    float fade=1.-smoothstep(36.,180.,dist);
    vec2 shift=wave*vec2(.006,.015)*(.25+.75*fade);
    // Filter low-resolution reflected edges along direction of ripple stretch.
    vec2 st=clamp(screen+shift,.001,.999);
    vec2 spread=vec2(.31,1.36)/vec2(textureSize(planarMap,0));
    vec4 land=texture(planarMap,st)*.4+
              .3*(texture(planarMap,st-spread)+texture(planarMap,st+spread));
    // Reflected target clears to transparent sky. Fade uncovered samples into sky radiance.
    if(nightLevel>0.)sky*=vec3(.21,.30,.45)*(1.45-nightLevel);
    vec3 reflected=hasPlanar?land.rgb+sky*(1.-land.a):sky;
    float facing=clamp(dot(view,n),0.,1.);
    float fresnel=.024+.976*pow(1.-facing,5.);
    float fleck=noise(p*.48+wave*.39+time*.017);
    vec3 depth=mix(vec3(.035,.32,.37),vec3(.035,.16,.23),smoothstep(9.,54.,dist));
    depth*=.84+.31*fleck;
    if(nightLevel>0.)depth*=.22;
    vec3 col=mix(depth,reflected*vec3(.84,.94,.99),.14+.8*fresnel);
    col+=vec3(1.,.98,.95)*pow(max(dot(r,sun),0.),480.)*1.65*sunPower*(1.-.94*nightLevel);
    if(airControl.x>0.){
        vec3 water=pow(max(col,vec3(0.)),vec3(2.2))*vec3(.86,.77,.69);
        col=pow(worldAtmosphere(water,eye,P,sun),vec3(1./2.2));
    }else col=mix(col,vec3(.82,.88,.94),smoothstep(115.,385.,dist)*.68);
    outputColor=vec4(col,1.);
}
