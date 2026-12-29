// Spot: march only the part of the ray inside the cone (outer angle, cut by the range sphere),
// so its samples stay dense across the shaft at any range. Brightest near the lamp: the beam
// spreads its light over a wider section with distance.
vec3 fogSpot(vec3 origin,vec3 dir,float span,float optical,vec4 lamp,vec3 color,vec4 axis,float scale){
    vec3 rel=lamp.xyz-origin;
    float center=dot(rel,dir);
    float width=1.0/lamp.w-max(0.0,dot(rel,rel)-center*center);
    if(width<=0.0)return vec3(0.0);
    float halfChord=sqrt(width);
    float a=max(0.0,center-halfChord),b=min(span,center+halfChord);
    if(b<=a)return vec3(0.0);
    float gain=length(axis.xyz);
    vec3 cone=axis.xyz/gain;
    // (dot(p-L,c))^2 = k^2 |p-L|^2 along p = origin + t dir.
    vec3 w=-rel;
    float dc=dot(dir,cone),wc=dot(w,cone),k2=axis.w*axis.w;
    float qa=dc*dc-k2,qb=2.0*(dc*wc-k2*dot(dir,w)),qc=wc*wc-k2*dot(w,w);
    float disc=qb*qb-4.0*qa*qc;
    float lo=a,hi=b;
    if(abs(qa)<1e-6){
        // Ray parallel to the cone's side: one crossing.
        if(abs(qb)>1e-6){
            float t=-qc/qb;
            if(dc>0.0)lo=max(lo,t);else hi=min(hi,t);
        }
    }else if(disc>=0.0){
        float r=sqrt(disc);
        float t1=(-qb-r)/(2.0*qa),t2=(-qb+r)/(2.0*qa);
        float t0=min(t1,t2),t3=max(t1,t2);
        if(qa<0.0){lo=max(lo,t0);hi=min(hi,t3);}
        // Ray direction inside the cone angle: inside before t0 or after t3; keep the forward nappe.
        else if(dc>0.0){if(dot(w+t3*dir,cone)<=0.0)return vec3(0.0);lo=max(lo,t3);}
        else{if(dot(w+t0*dir,cone)<=0.0)return vec3(0.0);hi=min(hi,t0);}
    }else if(qa<0.0)return vec3(0.0);
    if(hi<=lo)return vec3(0.0);
    float sum=0.0;
    for(int s=0;s<8;s++){
        vec3 d=origin+(lo+(hi-lo)*(float(s)+0.5)/8.0)*dir-lamp.xyz;
        float d2=max(dot(d,d),0.0001);
        float edge=max(0.0,1.0-d2*lamp.w);
        float f=clamp((dot(d*inversesqrt(d2),cone)-axis.w)*scale,0.0,1.0);
        sum+=edge*edge*f*f*(3.0-2.0*f)/(1.0+16.0*d2*lamp.w);
    }
    float t=0.5*(lo+hi);
    return color*(gain*exp(-optical*t/span)*sum*(hi-lo)/8.0*fogDensity(origin+t*dir)*0.53);
}
vec3 fogLamp(vec3 origin,vec3 dir,float span,float optical,int i){
    float cone=lampCone(i);
    return cone>0.0?fogSpot(origin,dir,span,optical,lampPosition(i),lampColor(i),lampAxis(i),cone)
        :fogPoint(origin,dir,span,optical,lampPosition(i),lampColor(i));
}
