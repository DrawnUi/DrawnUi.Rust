in vec3 P,N;
in vec2 UV;
in vec4 C,D,A;
uniform vec4 baseColor,surfaceParams;
uniform sampler2D decalMap,normalMap,metalRoughMap;
uniform bool scenery,hasLightField,hasDetail;
uniform sampler2D detailMap,wearMap;
uniform bool hasWear;
uniform vec2 wearRepeat;
uniform vec4 detailParams;
uniform sampler2D lightField;
uniform vec4 lightBounds;
uniform bool hasDecal,hasNormal,hasMR;
uniform vec3 eye,sun,sunColor,skyLight,groundLight,fogColor,emissive;
uniform vec2 fogRange,uvMotion;
uniform float gloss,reflection,alphaCutoff,shadowAmbient;
uniform int shading;
uniform sampler2D baseMap,aoMap,emissiveMap;
uniform sampler2DShadow shadowMap;
uniform samplerCube environmentMap;
uniform bool hasBase,hasAO,hasEmission,hasCube,hasShadow;
uniform mat4 lightVP;
uniform vec3 shadowSettings;
out vec4 outputColor;
float visibility(vec3 n) {
    if(!hasShadow) return 1.;
    vec3 q=(lightVP*vec4(P+n*shadowSettings.y,1.)).xyz*.5+.5;
    if(any(lessThan(q,vec3(0)))||any(greaterThan(q,vec3(1)))) return 1.;
    float v=0.;
    for(int x=-1;x<=1;x++) for(int y=-1;y<=1;y++)
        v+=texture(shadowMap,vec3(q.xy+vec2(x,y)*shadowSettings.z,q.z-shadowSettings.x));
    return v/9.;
}
// Integrate along texture motion with overlapping filtered footprints.
// Keep projected shadows, geometry and unrelated material maps sharp.
vec4 movingSample(sampler2D src,vec2 coords,vec2 flow){
    if(all(equal(flow,vec2(0.))))return texture(src,coords);
    vec2 dx=dFdx(coords),dy=dFdy(coords);
    vec2 span=flow*(1.-smoothstep(6.,28.,distance(P,eye)));
    float footprint=max(dot(dx,dx),dot(dy,dy));
    if(dot(span,span)<max(1e-12,footprint))return textureGrad(src,coords,dx,dy);
    vec2 segment=span/7.;
    vec2 along=normalize(span);
    vec2 across=vec2(-along.y,along.x);
    vec2 width=across*length(vec2(dot(dx,across),dot(dy,across)));
    vec4 sum=vec4(0.);
    for(int i=-3;i<=3;i++){
        float weight=4.-abs(float(i));
        sum+=weight*textureGrad(src,coords+float(i)*segment,width,segment);
    }
    return sum*(1./16.);
}
void main(){
    vec4 diffuse=baseColor*C;
    if(hasBase){
        vec4 base=movingSample(baseMap,UV,uvMotion);
#ifdef SRGB_BASE_MAP
        base.rgb=mix(base.rgb/12.92,pow((base.rgb+.055)/1.055,vec3(2.4)),step(vec3(.04045),base.rgb));
#endif
        diffuse*=base;
    }
    vec2 tile=hasDetail?detailParams.xy:vec2(1.);
    if(hasDetail){
        float grain=movingSample(detailMap,UV*tile,uvMotion*tile).g;
        diffuse.rgb*=clamp(grain*detailParams.z+detailParams.w,.24,2.4);
    }
    if(hasWear)diffuse.rgb*=texture(wearMap,UV*wearRepeat).rgb*2.;
    if(hasDecal){
        vec4 ink=texture(decalMap,UV);
        diffuse.rgb=mix(diffuse.rgb,ink.rgb,ink.a);
    }
    if(diffuse.a<alphaCutoff)discard;
    vec3 n=normalize(N)*(gl_FrontFacing?1.:-1.);
    if(hasNormal){
        vec3 dx=dFdx(P),dy=dFdy(P);
        vec2 a=dFdx(UV),b=dFdy(UV);
        vec3 u=cross(dy,n),v=cross(n,dx);
        vec3 T=u*a.x+v*b.x,B=u*a.y+v*b.y;
        float inv=inversesqrt(max(1e-18,max(dot(T,T),dot(B,B))));
        vec3 bump=movingSample(normalMap,UV*tile,uvMotion*tile).xyz*2.-1.;
        n=normalize(n*bump.z+(T*bump.x+B*bump.y)*inv);
    }
    vec3 view=normalize(eye-P);
    vec3 rgb=diffuse.rgb;
    vec3 localSpecular=vec3(0.);
    float beamDiffuse=1.;
    // Alpha carries outdoor light transmission. Sample level zero to keep
    // exposed terrain from bleeding through roofs via coarse mip levels.
    vec4 field=vec4(.5,.5,.5,1.);
    if(hasLightField)field=textureLod(lightField,(P.xz-lightBounds.xy)*lightBounds.zw,0.);
    if(shading!=0){
        float lambert=max(dot(n,sun),0.);
        float direct=visibility(n);
        vec3 hemi=mix(groundLight,skyLight,n.y*.5+.5)*mix(shadowAmbient,1.,direct);
#ifdef LOCAL_REFLECTION
        float fill=reflectionFill(A.z,field,direct,n);
        vec3 bounce;
        roadLighting(P,n,view,field.rgb*2.,hemi,direct,bounce);
        localSpecular=bounce*fill;
#else
        direct*=field.a;
        hemi=mix(vec3(.93),hemi,field.a);
#endif
        if(shading==3){
            vec2 mr=surfaceParams.xy;
            if(hasMR)mr*=texture(metalRoughMap,UV).bg;
            float metal=clamp(mr.x,0.,1.),rough=clamp(mr.y,.085,1.);
            beamDiffuse=1.-metal;
            float nv=max(.001,dot(n,view));
            vec3 h=normalize(sun+view);
            float nh=max(dot(n,h),0.),vh=max(dot(view,h),0.);
            vec3 f0=mix(vec3(.04),rgb,metal);
            vec3 F=f0+(1.-f0)*pow(max(1.-vh,0.),5.);
            float a2=pow(rough,4.);
            float q=nh*nh*(a2-1.)+1.;
            float d=a2/(3.141593*q*q);
            float k=(rough+1.)*(rough+1.)*.125;
            float vis=.25/(mix(nv,1.,k)*mix(lambert,1.,k));
            vec3 diffusePart=rgb*(1.-metal);
            rgb=diffusePart*hemi*(hasAO?texture(aoMap,UV).r:1.)+
                sunColor*lambert*direct*((1.-F)*diffusePart+d*vis*F);
            if(hasCube){
                vec3 fresnel=f0+(max(vec3(1.-rough),f0)-f0)*pow(max(1.-nv,0.),5.);
                vec3 env=textureLod(environmentMap,reflect(-view,n),rough*rough*7.).rgb*surfaceParams.w;
#ifdef LOCAL_REFLECTION
                vec3 emitters=localReflection(P,reflect(-view,n),rough,fresnel,lightBounds,env);
                env*=fill;
                coatResponse(diffuse.rgb,env,localSpecular);
                localSpecular+=emitters*mix(.48,1.,fill);
#else
                env*=field.a;
#endif
                rgb+=reflection*fresnel*env;
            }
        }else rgb*=hemi*(hasAO?texture(aoMap,UV).r:1.)+sunColor*lambert*direct;
        if(shading==2 && lambert>0.)
            rgb+=sunColor*direct*pow(max(dot(n,normalize(sun+view)),0.),gloss)*.65;
    }
    if(shading!=3 && hasCube && reflection>0.){
        float f=pow(1.-max(0.,dot(view,n)),3.);
        rgb=mix(rgb,texture(environmentMap,reflect(-view,n)).rgb*surfaceParams.w,field.a*reflection*(.27+.73*f));
    }
#ifndef LOCAL_REFLECTION
    rgb*=field.rgb*2.;
#endif
#ifdef LOCAL_HEADLIGHTS
    if(hasLightField && field.a<.999 && P.y<1.65){
        float light=beamLight(P,n)*(1.-field.a);
#ifdef LOCAL_REFLECTION
        // Projected beam contributes diffuse light only. Polished metal
        // already receives specular light from its environment.
        light*=beamDiffuse;
#endif
        vec3 roadLift=vec3(.075,.095,.115)*smoothstep(.78,.97,n.y);
        rgb+=vec3(.83,.93,1.)*light*(diffuse.rgb*.84+vec3(.022)+roadLift);
    }
#endif
    rgb+=localSpecular;
    rgb+=emissive*(hasEmission?texture(emissiveMap,UV).rgb:vec3(1.));
    if(surfaceParams.z>0.){
        rgb*=surfaceParams.z;
        rgb=clamp((rgb*(2.51*rgb+.03))/(rgb*(2.43*rgb+.59)+.14),0.,1.);
    }
    if(fogRange.y>fogRange.x)rgb=mix(rgb,fogColor,smoothstep(fogRange.x,fogRange.y,distance(eye,P)));
    outputColor=vec4(pow(max(rgb,vec3(0.)),vec3(1./2.2))*diffuse.a,diffuse.a);
    if(scenery)outputColor.a=1.-min(.99,gl_FragCoord.w*3.);
}
