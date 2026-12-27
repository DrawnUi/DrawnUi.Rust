#version 330 core
uniform float sunPower;
in vec3 P,N;
uniform sampler2D grass,grassNormal,cliff,cliffNormal;
uniform vec3 eye,sun,sunColor,skyLight,fogColor,shadowSettings;
uniform sampler2DShadow shadowMap;
uniform bool hasShadow;
uniform mat4 lightVP;
out vec4 outputColor;

float direct(vec3 n){
    if(!hasShadow)return 1.;
    vec3 q=(lightVP*vec4(P+n*shadowSettings.y,1.)).xyz*.5+.5;
    if(any(lessThan(q,vec3(0)))||any(greaterThan(q,vec3(1))))return 1.;
    return texture(shadowMap,vec3(q.xy,q.z-shadowSettings.x));
}
#define WORLD_AIR_SHADOW_INPUTS
//!include world/atmosphere.glsl
void main(){
    vec3 n=normalize(N);
    // Project vertical strata on cliff faces and meadow across flatter shelves.
    vec3 w=pow(abs(n),vec3(4.));
    w/=w.x+w.y+w.z;
    vec3 p=P*.069;
    p.y=-p.y*1.32+.09*sin(p.x*2.+p.z)+.16*sin(p.z*1.24);
    vec2 a=p.zy,b=p.xy,c=p.xz;
    vec3 rock=texture(cliff,a).rgb*w.x+texture(cliff,c).rgb*w.y+texture(cliff,b).rgb*w.z;
    vec2 nx=texture(cliffNormal,a).rg-.5;
    vec2 ny=texture(cliffNormal,c).rg-.5;
    vec2 nz=texture(cliffNormal,b).rg-.5;
    vec3 relief=w.x*vec3(0.,nx.y,nx.x)+w.y*vec3(ny.x,0.,-ny.y)+w.z*vec3(nz.x,nz.y,0.);
    vec2 uv=P.xz*.156;
    vec3 sod=texture(grass,uv).rgb;
    vec3 variation=texture(grass,mat2(.34,.21,-.21,.34)*uv).rgb;
    vec2 blades=texture(grassNormal,uv).rg-.5;
    float grain=dot(rock,vec3(.4,.45,.15));
    float meadow=smoothstep(.62,.92,n.y+(sod.g-.38)*.85)* (1.-smoothstep(11.,34.,P.y+9.*(variation.r-.4)));
    vec3 stone=mix(vec3(grain),rock,.16)*vec3(.87,.94,1.02);
    float snow=smoothstep(67.,80.,P.y+12.*n.y+13.*(grain-.48))*smoothstep(.39,.82,n.y);
    vec3 turf=mix(sod,variation,.29)*vec3(.81,1.07,1.04);
    vec3 color=mix(mix(stone,turf,meadow),vec3(.87,.91,.94),snow);
    vec3 bump=mix(relief*1.65,vec3(blades.x,0.,-blades.y)*.83,meadow);
    vec3 normal=normalize(n+(bump-n*dot(n,bump))*(1.-.77*snow));
    float sunlight=max(dot(normal,sun),0.)*direct(n);
    vec3 light=airControl.x>0.?skyLight*.45+sunlight*sunColor*.79
        :vec3(.32,.39,.48)+sunlight*sunPower*vec3(1.02,.97,.85);
    vec3 rgb=pow(color,vec3(2.2))*light;
    float d=distance(eye,P);
    float fog=smoothstep(75.,515.,d)*.39;
    vec3 haze=mix(vec3(.16,.29,.45),vec3(.32,.46,.63),smoothstep(115.,320.,d));
    rgb=airControl.x>0.?worldAtmosphere(rgb,eye,P,sun):mix(rgb,haze,fog);
    outputColor=vec4(pow(rgb,vec3(1./2.2)),1.);
}
