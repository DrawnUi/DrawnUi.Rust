in vec3 P,N;
in vec2 UV;
in vec4 C,D,A;
uniform vec4 baseColor,surfaceParams;
uniform sampler2D decalMap,normalMap,metalRoughMap;
uniform bool opaqueMask,scenery;
// Specialised programs (`gpu::specialise`): what the material and world use, built in, so the
// compiler drops the rest. The general program reads them as uniforms.
#ifdef WORLD_SPEC
const bool hasLightField=WS_LF,hasDetail=WS_DETAIL,hasWear=WS_WEAR,hasDecal=WS_DECAL,hasNormal=WS_NORMAL,hasMR=WS_MR;
const bool hasBase=WS_BASE,hasAO=WS_AO,hasEmission=WS_EMIT,hasCube=WS_CUBE,hasShadow=WS_SHADOW;
const int shading=WS_SHADING;
#if WS_COAT
uniform vec2 clearcoatParams;
#else
const vec2 clearcoatParams=vec2(0.);
#endif
#if WS_LIGHTS
uniform int worldLightCount;
#else
const int worldLightCount=0;
#endif
#if WS_WET
uniform vec4 wetParams;
#else
const vec4 wetParams=vec4(0.);
#endif
#else
uniform bool hasLightField,hasDetail,hasWear,hasDecal,hasNormal,hasMR;
uniform bool hasBase,hasAO,hasEmission,hasCube,hasShadow;
uniform int shading;
uniform vec2 clearcoatParams;
uniform int worldLightCount;
uniform vec4 wetParams;
#endif
uniform sampler2D detailMap,wearMap;
uniform vec2 wearRepeat;
//!include world/wetness.sksl
uniform vec4 detailParams;
uniform sampler2D lightField;
uniform vec4 lightBounds;
uniform vec3 eye,sun,sunColor,skyLight,groundLight,fogColor,emissive;
uniform vec2 fogRange,uvMotion;
//!include world/clearcoat.sksl
uniform float gloss,reflection,alphaCutoff,shadowAmbient;
uniform mat4 worldPos0,worldPos1,worldPos2;
uniform mat4 worldRgb0,worldRgb1,worldRgb2;
//!include world/lights.sksl
#ifdef WORLD_SPOTS
// Spot lights: built only into the variant of a world with spots (material_key).
uniform mat4 worldAxis0,worldAxis1,worldAxis2;
// 1 outside spot data (point light); smooth cone falloff from inner to outer angle.
float worldSpotCone(vec4 axis, float scale, vec3 pos, vec3 lamp) {
    if(scale<=0.)return 1.;
    float f=clamp((dot(normalize(pos-lamp),normalize(axis.xyz))-axis.w)*scale,0.,1.);
    return f*f*(3.-2.*f);
}
#endif
uniform sampler2D baseMap,aoMap,emissiveMap;
#ifdef WORLD_UV2
// Occlusion (or a baked shadow) on the second UV set, built only into the variant of a material
// with occlusion_uv2.
#define AO_UV A.xy
#else
#define AO_UV UV
#endif
uniform sampler2DShadow shadowMap;
uniform samplerCube environmentMap;
#ifdef WORLD_NEAR_SHADOWS
// The near shadow maps, one a layer, and where each lies in the far one (scale, shift).
uniform sampler2DArrayShadow nearShadowMap;
uniform vec3 nearShadowA,nearShadowB;
//!include world/near_shadow.sksl
#endif
#ifdef WORLD_DEPTH_FADE
// Soft depth fade, built only into the variant of a blended material with depth_fade: the
// opaque scene's depth and the camera's near, far and projection (1 = ortho).
uniform float depthFade;
uniform sampler2D opaqueDepthMap;
uniform vec3 depthCamera;
float worldEyeDepth(float z){
    return depthCamera.z>0.?mix(depthCamera.x,depthCamera.y,z)
        :2.*depthCamera.x*depthCamera.y/(depthCamera.y+depthCamera.x-(z*2.-1.)*(depthCamera.y-depthCamera.x));
}
float worldDepthFade(vec4 frag){
    float behind=worldEyeDepth(texelFetch(opaqueDepthMap,ivec2(frag.xy),0).r)-worldEyeDepth(frag.z);
    return clamp(behind/depthFade,0.,1.);
}
#endif
#ifdef WORLD_HDR
// A frame that keeps light above white (World3D::hdr), built only while it is on.
//!include world/range.sksl
#endif
#ifdef WORLD_AMBIENT
// Ambient occlusion (World3D::ambient_occlusion), built only while it is on: the shade at half size,
// the camera's near, far and projection with how far apart two depths are one surface (0 = off: a
// mirror's or a probe's pass), and half size over full.
uniform sampler2D ambientMap;
uniform vec4 ambientCamera;
uniform vec2 ambientScale;
//!include world/ambient.sksl
float worldAmbient(vec4 frag){
    if(ambientCamera.w<=0.)return 1.;
    float d=worldAmbientEye(frag.z,ambientCamera.xyz),apart=ambientCamera.w+d*.01+fwidth(d)*2.;
    vec2 at=frag.xy*ambientScale-.5,f=fract(at);
    ivec2 p=ivec2(floor(at)),last=textureSize(ambientMap,0)-1;
    // Where nothing around lies on this surface there is no shade.
    float sum=.001,weight=.001;
    for(int i=0;i<4;++i){
        ivec2 o=ivec2(i&1,i>>1);
        vec4 s=texelFetch(ambientMap,clamp(p+o,ivec2(0),last),0);
        float w=s.a*(o.x==1?f.x:1.-f.x)*(o.y==1?f.y:1.-f.y)*worldAmbientSame(worldAmbientUnpack(s.gb,ambientCamera.xyz),d,apart);
        sum+=s.r*w;
        weight+=w;
    }
    return sum/weight;
}
#endif
uniform mat4 lightVP;
uniform vec3 shadowSettings;
// Compared taps per side of the shadow filter (`shadow_samples`): 1 to 4, a define so the
// compiler unrolls the loop; one program per value (`fragment_variant`). The flag
// `WORLD_SHADOW_GRID_n` picks the code: the Vulkan text reader knows no `#if`.
#ifndef WORLD_SHADOW_GRID
#define WORLD_SHADOW_GRID 2
#define WORLD_SHADOW_GRID_2
#endif
#define WORLD_AIR_SHADOW_INPUTS
//!include world/atmosphere.glsl
out vec4 outputColor;
//!world_dynamic_probe
#ifdef WORLD_SKY
// A world with a sky (World3D::set_sky): fill and strengths packed by sky.rs, the next sky's cube.
uniform mat4 skyFillA,skyFillB;
uniform samplerCube environmentNext;
//!include world/sky.sksl
vec3 skyRadiance(vec3 ray,float rough){
    vec4 mixing=skyFillB[3];
    vec3 sky=textureLod(environmentMap,ray,worldSkyLevel(rough,mixing.w)).rgb*mixing.y;
    if(mixing.x>0.)sky=mix(sky,textureLod(environmentNext,ray,worldSkyLevel(rough,skyFillA[3].w)).rgb*mixing.z,mixing.x);
    return sky;
}
#endif
bool environmentActive(){
#ifdef WORLD_ENVIRONMENT
    return reflection>0.;
#else
#ifdef WORLD_DYNAMIC_PROBE
    return reflection>0.;
#else
#ifdef WORLD_SKY
    return reflection>0.;
#else
    return hasCube;
#endif
#endif
#endif
}
vec3 environmentRadiance(vec3 ray,float rough,float outdoor){
#ifdef WORLD_ENVIRONMENT
    // Outdoor visibility attenuates sky, never indoor emitters.
#ifdef WORLD_SKY
    vec3 sky=skyRadiance(ray,rough);
#else
    vec3 sky=hasCube?textureLod(environmentMap,ray,rough*rough*7.).rgb*surfaceParams.w:vec3(0.);
#endif
    return worldEnvironment(P,ray,rough,sky*outdoor);
#else
#ifdef WORLD_SKY
    vec3 sky=skyRadiance(ray,rough);
#else
    vec3 sky=hasCube?textureLod(environmentMap,ray,rough*rough*7.).rgb*surfaceParams.w:vec3(0.);
#endif
#ifdef LOCAL_REFLECTION
    return sky; // Custom hook computes its own sky visibility.
#else
    return sky*outdoor;
#endif
#endif
}
#ifdef WORLD_NEAR_SHADOWS
#define visibility farVisibility
#endif
float visibility(vec3 n) {
    if(!hasShadow) return 1.;
    vec3 q=(lightVP*vec4(P+n*shadowSettings.y,1.)).xyz*.5+.5;
    if(any(lessThan(q,vec3(0)))||any(greaterThan(q,vec3(1)))) return 1.;
#ifdef WORLD_SHADOW_GRID_2
    // Four filtered comparisons between the taps of a 3 x 3 kernel: the same soft edge at less
    // than half the texture reads (phone GPUs shade every pixel of the scene through this).
    float z=q.z-shadowSettings.x,o=.75*shadowSettings.z;
    float v=texture(shadowMap,vec3(q.xy+vec2(-o,-o),z))+texture(shadowMap,vec3(q.xy+vec2(o,-o),z))
           +texture(shadowMap,vec3(q.xy+vec2(-o,o),z))+texture(shadowMap,vec3(q.xy+vec2(o,o),z));
    return mix(1.,v*.25,worldShadowCoverage(q.x,q.y,q.z));
#else
    // g x g filtered comparisons over the same 3 x 3 texel kernel: 1 at the centre, 3 x 3 on its
    // texels, 4 x 4 at thirds.
    float z=q.z-shadowSettings.x,v=0.;
    const int g=WORLD_SHADOW_GRID;
    float k=(g==4?2./3.:1.)*shadowSettings.z;
    for(int y=0;y<g;y++) for(int x=0;x<g;x++)
        v+=texture(shadowMap,vec3(q.xy+(vec2(x,y)-.5*float(g-1))*k,z));
    return mix(1.,v/float(g*g),worldShadowCoverage(q.x,q.y,q.z));
#endif
}
#ifdef WORLD_NEAR_SHADOWS
#undef visibility
// The light one near map lets through, times its share of what is `left`. Both biases shrink with
// its texels, so shadows start closer to what casts them.
float nearVisibility(vec3 at,vec3 lift,vec3 place,float layer,inout float left) {
    vec3 q=at+lift/place.x;
    q.xy=q.xy*place.x+place.yz;
    float share=left*worldNearShadow(q.x,q.y);
    if(share<=0.||q.z<0.||q.z>1.) return 0.;
    left-=share;
    float z=q.z-shadowSettings.x/place.x,v=0.;
#ifdef WORLD_SHADOW_GRID_0
    int g=worldShadowGrid;
#else
    const int g=WORLD_SHADOW_GRID;
#endif
    // As the far map's filter: 2 x 2 taps between the texels of the 3 x 3 kernel, else on them.
    float k=(g==4?2./3.:g==2?1.5:1.)*shadowSettings.z;
    for(int y=0;y<g;y++) for(int x=0;x<g;x++)
        v+=texture(nearShadowMap,vec4(q.xy+(vec2(x,y)-.5*float(g-1))*k,layer,z));
    return share*v/float(g*g);
}
float visibility(vec3 n) {
    if(!hasShadow) return 1.;
    float left=1.;
    vec3 at=(lightVP*vec4(P,1.)).xyz*.5+.5,lift=(lightVP*vec4(n*shadowSettings.y*.5,0.)).xyz;
    float v=nearVisibility(at,lift,nearShadowA,0.,left);
    if(left>0.) v+=nearVisibility(at,lift,nearShadowB,1.,left);
    return left>0.?v+left*farVisibility(n):v;
}
#endif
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
    float wet=0.;
    if(hasWear){
        vec4 wear=texture(wearMap,UV*wearRepeat);
        wet=wear.a*wetParams.x;
        diffuse.rgb*=wear.rgb*2.*(1.-wet*wetParams.z);
    }
    if(hasDecal){
        vec4 ink=texture(decalMap,UV);
#ifdef MATERIAL_DECAL
        ink=materialDecal(UV,ink);
#endif
        diffuse.rgb=mix(diffuse.rgb,ink.rgb,ink.a);
    }
#ifdef WORLD_CUTOUT
    // Only in the program of a cutout material: a discard anywhere in a shader makes phone GPUs
    // shade pixels that something nearer covers.
    if(diffuse.a<alphaCutoff)discard;
#endif
    // Opaque materials cover the frame whatever their tint alpha (accepted cutout texels
    // included, with their atmospheric radiance): alpha only blends with Blend::Alpha.
    if(opaqueMask)diffuse.a=1.;
#ifdef WORLD_GLASS
    // Thin glass: `pane` (tint alpha, distance fade) fades the whole pane, `body` dims the tint,
    // `through` is the share of the background that passes. Highlights are never dimmed by body.
    float pane=C.a,body=diffuse.a/max(pane,.0001),through=1.-body;
#endif
    vec3 n=normalize(N)*(gl_FrontFacing?1.:-1.);
    vec3 coatNormal=n;
    if(hasNormal){
        vec3 dx=dFdx(P),dy=dFdy(P);
        vec2 a=dFdx(UV),b=dFdy(UV);
        vec3 u=cross(dy,n),v=cross(n,dx);
        vec3 T=u*a.x+v*b.x,B=u*a.y+v*b.y;
        float inv=inversesqrt(max(1e-18,max(dot(T,T),dot(B,B))));
        vec3 bump=movingSample(normalMap,UV*tile,uvMotion*tile).xyz*2.-1.;
        bump.xy*=1.-wet*wetParams.w;
        n=normalize(n*bump.z+(T*bump.x+B*bump.y)*inv);
    }
#ifdef MATERIAL_SURFACE
    materialSurface(P,UV,A,D,diffuse.rgb,n,coatNormal);
#endif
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
#ifdef WORLD_SKY
        vec3 hemi=worldSkyFill(skyFillA,skyFillB,n)*mix(shadowAmbient,1.,direct);
#else
        vec3 hemi=mix(groundLight,skyLight,n.y*.5+.5)*mix(shadowAmbient,1.,direct);
#endif
#ifdef WORLD_AMBIENT
        hemi*=worldAmbient(gl_FragCoord);
#endif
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
            rough=worldWetRough(rough,wetParams.y,wet);
            beamDiffuse=1.-metal;
            float nv=max(.001,dot(n,view));
            vec3 h=normalize(sun+view);
            float nh=max(dot(n,h),0.),vh=max(dot(view,h),0.);
            vec3 f0=mix(vec3(.04),rgb,metal);
            vec3 F=f0+(1.-f0)*pow(max(1.-vh,0.),5.);
            float a2=pow(rough,4.);
            if(hasNormal){vec3 across=dFdx(n),down=dFdy(n);a2=worldGlint(a2,dot(across,across)+dot(down,down));}
            float q=nh*nh*(a2-1.)+1.;
            float d=a2/(3.141593*q*q);
            float k=(rough+1.)*(rough+1.)*.125;
            float vis=.25/(mix(nv,1.,k)*mix(lambert,1.,k));
            vec3 diffusePart=rgb*(1.-metal);
#ifdef WORLD_GLASS
            diffusePart*=body;
#endif
            rgb=diffusePart*hemi*(hasAO?texture(aoMap,AO_UV).r:1.)+
                sunColor*lambert*direct*((1.-F)*diffusePart+d*vis*F);
            if(worldLightCount>0){
                for(int j=0;j<4;++j){
                    if(j>=worldLightCount)break;
#ifdef WORLD_SPOTS
                    rgb+=worldPointTerm(worldPos0[j],worldRgb0[j].rgb,P,n,view,diffusePart,f0,a2,k,nv)*worldSpotCone(worldAxis0[j],worldRgb0[j].a,P,worldPos0[j].xyz);
#else
                    rgb+=worldPointTerm(worldPos0[j],worldRgb0[j].rgb,P,n,view,diffusePart,f0,a2,k,nv);
#endif
                }
                for(int j=0;j<4;++j){
                    if(j+4>=worldLightCount)break;
#ifdef WORLD_SPOTS
                    rgb+=worldPointTerm(worldPos1[j],worldRgb1[j].rgb,P,n,view,diffusePart,f0,a2,k,nv)*worldSpotCone(worldAxis1[j],worldRgb1[j].a,P,worldPos1[j].xyz);
#else
                    rgb+=worldPointTerm(worldPos1[j],worldRgb1[j].rgb,P,n,view,diffusePart,f0,a2,k,nv);
#endif
                }
                for(int j=0;j<4;++j){
                    if(j+8>=worldLightCount)break;
#ifdef WORLD_SPOTS
                    rgb+=worldPointTerm(worldPos2[j],worldRgb2[j].rgb,P,n,view,diffusePart,f0,a2,k,nv)*worldSpotCone(worldAxis2[j],worldRgb2[j].a,P,worldPos2[j].xyz);
#else
                    rgb+=worldPointTerm(worldPos2[j],worldRgb2[j].rgb,P,n,view,diffusePart,f0,a2,k,nv);
#endif
                }
            }
            if(environmentActive()){
                vec3 fresnel=f0+(max(vec3(1.-rough),f0)-f0)*pow(max(1.-nv,0.),5.);
                vec3 env=environmentRadiance(reflect(-view,n),rough,field.a);
#ifdef LOCAL_REFLECTION
                vec3 emitters=localReflection(P,reflect(-view,n),rough,fresnel,lightBounds,env);
                env*=fill;
                coatResponse(diffuse.rgb,env,localSpecular);
                localSpecular+=emitters*mix(.48,1.,fill);
#endif
#ifdef WORLD_DYNAMIC_PROBE
                env=probeLighting(P,reflect(-view,n),rough,env);
#endif
                rgb+=mix(reflection,1.,wet)*fresnel*env;
#ifdef WORLD_GLASS
                through*=1.-clamp(mix(reflection,1.,wet)*max(fresnel.r,max(fresnel.g,fresnel.b)),0.,1.);
#endif
            }
            // Independent smooth dielectric interface over potentially bumped base.
            if(clearcoatParams.x>0.){
                float strength=min(1.,clearcoatParams.x);
                float cr=clamp(clearcoatParams.y,.085,1.);
                float cv=clamp(dot(coatNormal,view),.001,1.);
                float cl=max(dot(coatNormal,sun),0.);
                float cf=worldCoatFresnel(cv);
                float transmission=1.-strength*cf;
                rgb*=transmission;
                localSpecular*=transmission;
                beamDiffuse*=transmission;
                vec3 layer=sunColor*direct*worldCoatDirect(cv,cl,dot(coatNormal,h),vh,cr);
                if(environmentActive()){
                    vec3 ray=reflect(-view,coatNormal);
                    vec3 radiance=environmentRadiance(ray,cr,field.a);
#ifdef LOCAL_REFLECTION
                    vec3 lamps=localReflection(P,ray,cr,vec3(cf),lightBounds,radiance);
                    layer+=lamps*mix(.48,1.,fill);
                    radiance*=fill;
#endif
#ifdef WORLD_DYNAMIC_PROBE
                    radiance=probeLighting(P,ray,cr,radiance);
#endif
                    layer+=reflection*cf*radiance;
#ifdef WORLD_GLASS
                    through*=1.-clamp(reflection*strength*cf,0.,1.);
#endif
                }
                rgb+=strength*layer;
            }
        }else rgb*=hemi*(hasAO?texture(aoMap,AO_UV).r:1.)+sunColor*lambert*direct;
        if(shading==2 && lambert>0.)
            rgb+=sunColor*direct*pow(max(dot(n,normalize(sun+view)),0.),gloss)*.65;
    }
#ifdef WORLD_SKY
    if(shading!=3 && reflection>0.){
        float f=pow(1.-max(0.,dot(view,n)),3.);
        rgb=mix(rgb,skyRadiance(reflect(-view,n),0.),field.a*reflection*(.27+.73*f));
    }
#else
    if(shading!=3 && hasCube && reflection>0.){
        float f=pow(1.-max(0.,dot(view,n)),3.);
        rgb=mix(rgb,texture(environmentMap,reflect(-view,n)).rgb*surfaceParams.w,field.a*reflection*(.27+.73*f));
    }
#endif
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
#ifdef WORLD_GLASS
        light*=body;
#endif
        vec3 roadLift=vec3(.075,.095,.115)*smoothstep(.78,.97,n.y);
        rgb+=vec3(.83,.93,1.)*light*(diffuse.rgb*.84+vec3(.022)+roadLift);
    }
#endif
    rgb+=localSpecular;
    vec3 glow=hasEmission?texture(emissiveMap,UV).rgb:vec3(1.);
#ifdef SRGB_EMISSIVE_MAP
    glow=mix(glow/12.92,pow((glow+.055)/1.055,vec3(2.4)),step(vec3(.04045),glow));
#endif
    rgb+=emissive*glow;
    if(surfaceParams.z>0.){
        rgb*=surfaceParams.z;
#ifdef WORLD_HDR
        rgb=worldWide(rgb);
#else
        rgb=clamp((rgb*(2.51*rgb+.03))/(rgb*(2.43*rgb+.59)+.14),0.,1.);
#endif
    }
#ifdef WORLD_GLASS
    // Haze in front of the pane counts for the share the pane covers; the rest is on the background.
    float cover=max(1.-through,.001);
    rgb/=cover;
#endif
    if(airControl.x>0.)rgb=worldAtmosphere(rgb,eye,P,sun);
    else if(fogRange.y>fogRange.x)rgb=mix(rgb,fogColor,smoothstep(fogRange.x,fogRange.y,distance(eye,P)));
#ifdef WORLD_GLASS
    outputColor=vec4(pow(max(rgb*cover,vec3(0.)),vec3(1./2.2)),cover)*pane;
#else
    outputColor=vec4(pow(max(rgb,vec3(0.)),vec3(1./2.2))*diffuse.a,diffuse.a);
#endif
#ifdef WORLD_DEPTH_FADE
    if(depthFade>0.)outputColor*=worldDepthFade(gl_FragCoord);
#endif
    if(scenery)outputColor.a=1.-min(.99,gl_FragCoord.w*3.);
}
