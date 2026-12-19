struct PassData {float4 a; float4 b;};
cbuffer Params : register(b0) {
    float2 center; float2 extent;
    float angle; float alpha; float kind; float style;
    float seconds; float aspect; float speed; float seed;
    float3 tint; float strength;
    float2 crop; float effect; float screenRatio;
    float radius; float heading; float spread; float height;
    float count; float2 cursor; float spawn;
    PassData passes[16];
    float2 life; float minSize; float drag;
    float2 offset; float2 gravity; float4 velocity;
    float2 fade; float2 oscillation;
    float4 colorFrom; float4 colorTo;
    float4 angular, swing, driftAxis, preset, sprite;
    float4 detail[80];
    float4 frameOriginX,frameY;
};
Texture2D masks[16]:register(t3);
Texture2D planeUV:register(t2);
Texture2D source : register(t0);
SamplerState linearClamp : register(s0);

struct Varying {
    float2 uv : LOC0;
    float4 position : SV_Position;
    float2 variation : TEXCOORD1;
};

float hash(float n){ return frac(sin(n)*43758.5453); }
float hash2(float2 p){
    float3 q=frac(p.xyx*float3(.1031,.1030,.0973));
    q+=dot(q,q.yzx+33.33);
    return frac((q.x+q.y)*q.z);
}
float noise(float2 p){
    float2 i=floor(p),f=frac(p);
    f=f*f*(3.-2.*f);
    return lerp(lerp(hash2(i),hash2(i+float2(1,0)),f.x),
                lerp(hash2(i+float2(0,1)),hash2(i+1),f.x),f.y);
}
float fbm(float2 p){
    float v=.55*noise(p);
    p=mul(float2x2(1.7,-1.2,1.2,1.7),p);
    v+=.26*noise(p+7.13);
    v+=.13*noise(p*2.15);
    return v+.06*noise(p*4.25);
}
float2 rotate(float2 p,float a){
    float c=cos(a),s=sin(a);
    return float2(c*p.x-s*p.y,s*p.x+c*p.y);
}
Varying vertex(uint id : SV_VertexID, uint inst : SV_InstanceID) {
    Varying o;
    float2 uv=float2(id&1,id>>1);
    float2 rel=uv-.5;
    float2 pointPos=rel*extent;
    o.variation=1;
    if(kind==2) {
        float key=inst*5.79+seed*3.1+10.;
        float r=hash(key);
        float2 start=float2(hash(key+1.),hash(key+2.));
        float t=seconds*speed;
        if(spawn>0){
            float lifetime=max(.03,lerp(life.x,life.y,r));
            float cycle=(t+preset.y)/lifetime+(inst+hash(key+3.))/max(1.,sprite.w);
            float u=frac(cycle),age=u*lifetime;
            float k=key+floor(cycle)*123.1;
            float2 launch=float2(hash(k+4.),hash(k+5.));
            if(spawn==2)launch=.5+.5*sqrt(lerp(preset.x*preset.x,1.,launch.y))*rotate(float2(1,0),launch.x*6.28318);
            float2 v=lerp(velocity.xy,velocity.zw,float2(hash(k+6.),hash(k+7.)));
            float travel=drag>.0001?(1.-exp(-drag*age))/max(.0001,drag):age;
            float2 pos=offset+(launch-.5)*extent*spread/30.+rotate(v*travel+gravity*age*travel*.5,heading);
            float freq=lerp(swing.z,swing.w,hash(k+11.));
            float phase=lerp(driftAxis.x,driftAxis.y,hash(k+12.))*6.283185;
            pos+=driftAxis.zw*lerp(swing.x,swing.y,hash(k+13.))*sin(age*freq+phase);
            float size=radius*lerp(minSize,1.,hash(k+8.));
            float2 shape=(uv*2.-1.)*float2(1./screenRatio,1.)*size/1080.;
            float turn=lerp(angular.x,angular.y,hash(k+14.))+age*lerp(angular.z,angular.w,hash(k+15.));
            shape=rotate(shape*float2(screenRatio*(preset.w==2?1.:max(.001,preset.z)),1.),-turn)/float2(screenRatio,1.);
            if(style==1)shape=rotate(shape*float2(.35,2.3),.45);
            if(style==2)shape*=float2(.09,1.);
            pointPos=pos+shape;
            float opacity=smoothstep(0.,max(.001,fade.x),u)*smoothstep(0.,max(.001,fade.y),1.-u)*lerp(sprite.y,sprite.z,hash(k+16.));
            if(colorTo.w>0)opacity*=saturate(1.-lerp(oscillation.x,oscillation.y,hash(k+17.))*(.5+.5*sin(age*lerp(colorFrom.w,colorTo.w,r)+key)));
            o.variation=float2(opacity,hash(k+9.));
        }else{
        float2 dir=rotate(float2(0,-1),heading);
        float2 origin=start+(dir*t)*(.032+.07*r);
        origin.x+=sin(t*.72+key)*.0015*spread;
        if(style==2)origin+=dir*t*.44;
        if(style==5)origin.y+=cos(key+t)*.06;
        float2 pos=frac(origin);
        float2 shape=(uv*2.-1.)*float2(1./screenRatio,1.)*radius*(.4+1.24*r)/1080.;
        if(style==1 || style==2)shape=rotate(shape*float2(.35,style==1?2.3:6.),heading);
        pointPos=(pos-.5)*extent+shape;
        o.variation=float2((.38+.62*pow(abs(sin(seconds*(.52+r)+key)),3.))*saturate(min(min(pos.x,pos.y),1.-max(pos.x,pos.y))*22.),r);
        }
    }
    pointPos=rotate(pointPos*float2(screenRatio,1),angle)/float2(screenRatio,1);
    o.position=float4((pointPos+center)*float2(2.,-2.),0,1);
    o.uv=uv;
    return o;
}

float3 spectrum(float2 p,float t){
    float2 m=cursor*float2(aspect,1.);
    float d=distance(p,m);
    p=rotate(p+.05*m,.53);
    p.y+=-.132+.038*exp(-d*d*7.)+.09*sin(p.x*3.1+t*.18);
    float3 c=lerp(float3(.025,.034,.069),float3(.091,.078,.147),saturate(.6-p.y));
    [unroll]for(int i=0;i<5;i++){
        float f=i*.25;
        float a=3.1*p.x+.56*f+.3*sin(.14*t+f*2.7);
        float y=p.y+.14*cos(a)+.11*sin(p.x*4.8-.13*t+f*2.)+.54*(f-.5);
        float h=sin(a*.78+f*4.-t*.15)*.5+.5;
        float3 silk=lerp(float3(.17,.43,.48),float3(.41,.30,.56),h);
        silk=lerp(silk,float3(.62,.42,.4),smoothstep(.75,1.,h)*f);
        float rim=exp(-abs(y)*36.);
        float shade=exp(-abs(y)*9.)*(.46+.33*cos(12.*y+a+f*4.));
        float lines=.018*sin(1100.*y+4.*sin(a))*exp(-abs(y)*12.);
        c=lerp(c,float3(.038,.041,.087),.66*smoothstep(-.004,.012,y));
        c+=silk*(shade+rim*.31+lines)+.083*exp(-abs(y)*285.);
    }
    return c*(1.02-.14*dot(p,p));
}
float3 skyPoints(float2 uv,float freq){
    float2 q=uv*freq;
    float2 cell=floor(q);
    float h=hash2(cell);
    float2 z=frac(q)-.18-.64*float2(hash2(cell+5.1),hash2(cell+13.8));
    float r=dot(z,z);
    float bright=smoothstep(.87,1.,h);
    return lerp(float3(.45,.7,1.),float3(1.,.82,.64),hash2(cell+25.))*
        (exp(-r*940.)+.047*exp(-r*65.))*bright*bright;
}
float2 advanceRay(float2 state,float arc){
    float dt=arc/16.;
    float u=state.x, v=state.y;
    [unroll]for(int i=0;i<16;i++){
        v+=dt*.5*u*(1.5*u-1.);
        u=clamp(u+v*dt,-1.,2.);
        v+=dt*.5*u*(1.5*u-1.);
    }
    return float2(u,v);
}
float4 accretion(float u,float2 dir,float t){
    float r=1./max(.001,u);
    float envelope=smoothstep(2.78,3.8,r)*(1.-smoothstep(8.,18.,r));
    float temp=pow(saturate(3.9/r),1.85);
    float beam=1.-.53*dir.x*sqrt(saturate(4./r));
    float2 rot=rotate(dir,t*3.1/pow(max(r,2.),1.5)+.55*r);
    float warp=fbm(rot*3.+r*.62);
    float grain=fbm(float2(5.2*r+rot.x+1.5*warp,rot.y*3.+rot.x));
    float strands=lerp(noise(float2(r*25.+grain+warp,rot.y*6.)),.5,saturate(fwidth(r)*16.));
    float emission=(.28+.86*grain*grain+.31*strands+.22*warp)*temp*beam;
    float3 heat=lerp(float3(.65,.27,.12),float3(1.,.83,.63),sqrt(temp)*.88);
    heat+=.12*float3(.34,.62,.97)*temp*beam;
    return float4(heat*emission,envelope);
}
float3 orbit(float2 p,float t){
    p=rotate(p,.095);
    float d=max(.00001,length(p));
    float2 radial=p/d;
    float rs=.065;
    float b=d/rs;
    float inclination=.092+.009*sin(t*.097);
    float phi=atan2(inclination,radial.y);
    float2 dir=normalize(float2(radial.x*sin(phi),cos(phi))+.00001);
    float2 ray=advanceRay(float2(0.,1./max(b,.1)),phi);
    float4 front=accretion(ray.x,dir,t);
    float2 secondary=advanceRay(ray,3.141593);
    float4 back=accretion(secondary.x,-dir,t);
    float impact=b-2.598;
    float2 sky=radial*(d-rs*log(1.+2./max(.001,impact)))+float2(t*.001,0.);
    float dust=fbm(sky*float2(2.6,6.1)+42.);
    float band=exp(-abs(sky.y+.2*sky.x-.13)*5.);
    float3 bg=float3(.009,.013,.022)+float3(.12,.133,.16)*dust*dust*(.44+band);
    bg+=.58*skyPoints(sky,52.)+.28*skyPoints(sky,109.);
    float3 c=bg*smoothstep(.0,.07,impact);
    c=lerp(c,back.rgb*.49,back.a);
    float photon=exp(-abs(impact)*57.)+.22*exp(-abs(impact)*8.);
    c+=float3(.83,.61,.43)*photon*.61;
    c=lerp(c,front.rgb,front.a);
    float glow=exp(-abs(p.y-.027)*19.)*exp(-1.35*abs(p.x));
    c+=float3(.31,.18,.083)*(glow+.20*exp(-abs(impact)*1.37))*(1.-.48*radial.x)*smoothstep(-.42,-.01,impact);
    return pow(1.-exp(-max(0.,c)*1.47),.86);
}
float3 mercury(float2 p,float t){
    float2 m=cursor*float2(aspect,1.);
    float2 diff=p-m;
    float d=length(diff);
    float2 q=rotate(p+.095*m,-.45)*2.;
    float k=t*.14;
    q+=.052*diff*exp(-d*3.)*sin(d*19.-t*1.35);
    [unroll]for(int j=1;j<=4;j++){
        float f=j;
        q+=.38/f*cos(q.yx*(1.56*f)+float2(k+f,1.7-k*.87)+.46*sin(q.xy*2.-k));
    }
    float z=q.y+.3*sin(q.x*1.65+k)+.14*sin(3.2*q.y+q.x*.9-k);
    float h=sin(5.*z+.42*sin(q.x*3.+k))*.5+.5;
    float3 c=lerp(float3(.034,.046,.069),float3(.27,.32,.38),smoothstep(.11,.96,h));
    c+=float3(.26,.29,.31)*exp(-abs(h-.79)*10.);
    c+=float3(.24,.205,.168)*exp(-abs(h-.22)*19.)*(.5+.45*cos(q.x*2.+k));
    c+=float3(.14,.155,.18)*exp(-abs(h-.755)*72.);
    c+=float3(.085,.12,.155)*exp(-d*4.);
    return c*(.84+.16*cos(p.y*6.+q.x));
}
float3 evening(float2 p,float t){
    float2 sun=p-float2(.265,-.071);
    float r=length(sun);
    float3 c=lerp(float3(.078,.106,.192),float3(.78,.449,.337),smoothstep(-.55,.09,p.y));
    float dusk=fbm(p*float2(3.8,12.)+float2(.026*t,0.));
    c*=.77+.28*dusk;
    c+=float3(.37,.205,.082)*exp(-r*5.2);
    c=lerp(c,float3(.97,.795,.577),1.-smoothstep(.063,.065,r));
    [unroll]for(int j=0;j<6;j++){
        float f=j/5.;
        float x=p.x*(2.6+f*1.3)+j*9.1;
        float ridge=.24*f-.014+.095*sin(x*2.1)+.26*(fbm(float2(x*2.,j+22.))-.5);
        float mist=fbm(float2(p.x*3.+t*.029,p.y*16.+j));
        float3 mountain=lerp(float3(.405,.267,.314),float3(.03,.042,.083),f);
        mountain+=float3(.12,.082,.065)*mist*exp(-abs(p.y-ridge)*10.);
        c=lerp(c,mountain,smoothstep(ridge-.002,ridge+.002,p.y));
    }
    return c;
}
float3 jade(float2 p,float t){
    float2 q=rotate(p,.33)*2.1;
    float a=fbm(q+float2(.025*t,3.7));
    float b=fbm(q*1.6+1.75*a-float2(0.,.04*t));
    float c=fbm(q+2.7*float2(a,b)+float2(.017*t,.024*t));
    float3 fog=lerp(float3(.014,.039,.056),float3(.068,.236,.227),smoothstep(.15,.64,c));
    fog+=float3(.31,.36,.33)*smoothstep(.52,.92,c)*(.35+.86*b);
    fog+=float3(.12,.15,.152)*exp(-abs(q.y+1.35*a-.6)*2.)*c;
    return fog*(1.-.37*dot(p,p));
}
float2 readMask(int n,float2 uv){
    float2 m=0.;
    [unroll]for(int j=0;j<16;j++){
        [branch]if(n==j)m=masks[j].SampleLevel(linearClamp,uv,0).rg;
    }
    return m;
}
void animate(inout float2 uv,float t,inout float opacity,inout float2 chroma,inout float3 light) {
    float2 at=uv;
    [loop] for(int j=0;j<(int)count;j++){
        float4 a=passes[j].a,b=passes[j].b;
        int mode=(int)a.x;
        float2 mask=1.;
        [branch] if(a.y>0)mask=readMask(j,at);
        if(mode>=13)continue;
        if(mode==2){
            float2 motion=(mask*255.-127.)/127.;
            float phase=t*a.w*3.14159;
            float2 wave=sin(phase+float2(a.z,b.y)*length(motion));
            uv+=motion*wave*b.x*b.x*lerp(b.z,b.w,saturate(length(motion)*4.));
            continue;
        }
        float weight=mask.r;
        if(mode==4){opacity*=a.z*weight;continue;}
        [branch] if(weight<.001)continue;
        float time=t*a.w;
        if(mode==1){
            float2 dir=float2(-sin(a.z),cos(a.z));
            float wave=sin(dot(uv,dir)*b.y+time);
            float curve=sign(wave)*pow(abs(wave),max(.01,b.z));
            uv+=float2(dir.y,-dir.x)*curve*b.x*b.x*weight;
        }else if(mode==3){
            float v=pow(saturate(uv.y),max(.01,b.w));
            float phase=6.28318*a.z+time+uv.y*b.y*12.;
            uv+=float2(sin(phase)*b.z,cos(phase*.73)*(1.-b.z))*b.x*b.x*.05*v*weight;
        }else if(mode==5){
            float2 v=at-.5;
            float2 drift=float2(noise(v*2.+time+a.z),noise(v*2.-time+5.2))-.5;
            uv+=weight*.0015*b.x*b.yz*(drift*b.w+sin(time*2.+a.z)*.35);
        }else if(mode==6){
            uv+=cursor*b.yz*b.x*.005*(weight-a.z);
        }else if(mode==7){
            float2 flow=float2(cos(a.z),sin(a.z));
            float f=noise(uv*float2(b.z,b.y)-time*flow);
            uv+=flow*weight*b.x*(f-.5);
        }else if(mode==8){
            float2 q=uv*(12.+b.y*80.);
            float v=sin(q.x+sin(q.y+time)+time+a.z)+cos(q.y+sin(q.x+time*2.)-time);
            light+=float3(.22,.38,.55)*exp(-9.*abs(v))*weight*b.x*b.w*.35;
            uv+=v*.0004*b.z*weight*b.x;
        }else if(mode==9){
            float2 d=uv-a.zw;
            uv+=d*dot(d,d)*b.x*.16*weight/max(.1,b.y);
        }else if(mode==10){
            float2 d=uv-a.zw;
            chroma+=lerp(float2(1,0),d,b.y)*weight*b.x*.001;
        }else if(mode==11){
            float scanline=frac(uv.y-time*.22);
            float err=exp(-abs(scanline-a.z)*52.);
            float grit=hash2(float2(floor(uv.y*540.),floor(time*24.)))-.5;
            uv.x+=b.x*b.y*(err+.08)*grit*.035*weight;
            light+=grit*b.w*b.x*(.03+.25*err)*weight;
            chroma.x+=b.z*.003*weight*b.x;
        }else if(mode==12){
            float4 top=detail[5*j],bottom=detail[5*j+1],startColor=detail[5*j+2],endColor=detail[5*j+3],settings=detail[5*j+4];
            float heightSpan=(bottom.y+bottom.w-top.y-top.w)*.5;
            float v=(at.y-(top.y+top.w)*.5)/(abs(heightSpan)<.0001?1.:heightSpan);
            float2 leftEdge=lerp(top.xy,bottom.zw,v),rightEdge=lerp(top.zw,bottom.xy,v);
            float2 delta=rightEdge-leftEdge;
            float u=dot(at-leftEdge,delta)/max(.0001,dot(delta,delta));
            float beam=u*settings.z/(max(.05,a.z)+max(0.,v)*settings.w);
            float field=noise(float2(beam*18.*b.y+time*.17,time*.23));
            field=lerp(field,fbm(float2(beam*52.,time*.3)),saturate(b.z));
            float falloff=smoothstep(0.,max(.001,settings.x),min(u,1.-u))*smoothstep(0.,max(.001,settings.y),min(v,1.-v));
            float ray=smoothstep(.15,.4+.58*endColor.a,field)*pow(saturate(1.-v),max(.01,startColor.a));
            light+=lerp(startColor.rgb,endColor.rgb,saturate(v))*ray*falloff*weight*b.x*.55;
        }
    }
}
float4 media(float2 uv){
    if(frameY.z>0.)uv=frameOriginX.xy+frameOriginX.zw*uv.x+frameY.xy*uv.y;
    float4 color=source.SampleLevel(linearClamp,uv,0);
    if(spawn==0)return color;
    float2 chroma=planeUV.SampleLevel(linearClamp,uv,0).rg - 128./255.;
    float y=color.r;
    if(spawn<=2.){y=(y-16./255.)*255./219.;chroma*=255./224.;}
    float3 rgb=fmod(spawn,2.)==1.?float3(1.5748*chroma.y,-.187324*chroma.x-.468124*chroma.y,1.8556*chroma.x):float3(1.402*chroma.y,-.344136*chroma.x-.714136*chroma.y,1.772*chroma.x);
    return float4(saturate(y+rgb),1.);
}
float4 pixel(Varying i) : SV_Target {
    float2 uv=i.uv;
    float t=seconds*speed;
    float2 p=(uv-.5)*float2(aspect,1.);
    float4 col=1;
    if(kind==2){
        float2 u=uv*2.-1.;
        float d=length(u);
        float a=saturate(1.-d);
        if(style==0) a=a*a+exp(-abs(u.x*u.y)*60.)*a*.4;
        if(style==1) col.rgb=float3(1.,.64,.35);
        if(style==2) a*=.5+uv.y;
        if(style==3){
            u.y=-u.y+.15;
            u.x*=.95;u.y-=sqrt(abs(u.x))*.68;
            a=saturate((.69-length(u))*17.);
            col.rgb=float3(1.,.61,.77);
        }
        if(style==4) a=smoothstep(.08,.5,a);
        if(style==5) {col.rgb=float3(1.,.88,.28);a=pow(a,3.);}
        if(spawn>0)col.rgb=lerp(colorFrom.rgb,colorTo.rgb,i.variation.y);
        if(spawn>0){
            if(preset.w==4){
                float4 sampleColor=source.SampleLevel(linearClamp,uv*crop,0);
                col.rgb*=sampleColor.rgb;a=sampleColor.a;
            }else if(preset.w==1){
                float beam=uv.x+.07*u.y;
                float rays=.18+.55*noise(float2(beam*18.,3.))+.27*noise(float2(beam*66.,1.));
                a=rays*rays*smoothstep(0.,.24,uv.y)*(1.-smoothstep(.26,1.,uv.y))*(1.-smoothstep(.1,.94,abs(u.x)))*.34;
            }else if(preset.w==2){
                a=(1.-smoothstep(.05,1.,d))*.57;
                col.rgb*=float3(.88,.96,1.);
            }else if(preset.w==3){a=exp(-5.*d*d);}
            col.rgb*=sprite.x;
        }
        col.a=a*i.variation.x;
    }else{
        if(effect==1)uv+=strength*.016*sin(float2(uv.y*23.,uv.x*17.)+t*1.4);
        if(effect==4)uv.x+=strength*.046*sin(t*1.8+uv.y*3.)*uv.y;
        float opacity=1.;
        float2 chroma=0.;
        float3 light=0.;
        [branch]if(count>0)animate(uv,t,opacity,chroma,light);
        if(kind==0){
            p=(uv-.5)*float2(aspect,1.);
            [branch]if(style==0) col.rgb=spectrum(p,t);
            else if(style==1) col.rgb=orbit(p,t);
            else if(style==2) col.rgb=mercury(p,t);
            else if(style==3) col.rgb=evening(p,t);
            else if(style==5){col=float4(light,1.);light=0.;}
            else col.rgb=jade(p,t);
            col.rgb+=(hash2(i.position.xy)-.5)*.009;
        }else{
            col=media(uv*crop);
            [loop]for(int j=0;j<(int)count;j++){
                float4 a=passes[j].a,b=passes[j].b;
                if(a.x<13)continue;
                float m=1.;
                if(a.x==16){
                    float2 grid=max(1.,floor(float2(screenRatio,1.)*height*b.y*abs(extent)));
                    float2 cell=uv*grid;
                    float3 baseColor=media((floor(cell)+.5)/grid*crop).rgb;
                    float lum=saturate(dot(baseColor,float3(.21,.72,.07)));
                    float glyph=floor((b.z>0?1.-lum:lum)*(a.z*a.w-1.)+.5);
                    float2 atlas=(float2(fmod(glyph,a.z),floor(glyph/a.z))+frac(cell))/a.zw;
                    float ink=readMask(j,atlas).r;
                    float3 fg=b.w==4?baseColor:detail[5*j+1].rgb;
                    col.rgb=lerp(col.rgb,lerp(detail[5*j].rgb,fg,ink),saturate(b.x));
                    continue;
                }
                if(a.y>0)m=readMask(j,i.uv).r;
                if(a.x==13){
                    float3 c=float3(a.zw,b.y);
                    col.rgb=lerp(col.rgb,b.z==25?col.rgb*c:c,saturate(m*b.x));
                }else if(a.x==14){
                    float2 d=a.zw*4./height;
                    float3 avg=(media((uv+d)*crop).rgb+media((uv-d)*crop).rgb+media((uv+d*float2(-1,1))*crop).rgb+media((uv+d*float2(1,-1))*crop).rgb)*.25;
                    col.rgb+=(col.rgb-avg)*b.x*m;
                }else if(a.x==15){
                    float2 stepUV=float2(cos(a.z),sin(a.z))*a.w*.0125;
                    float shine=0.;
                    [unroll]for(int n=0;n<6;n++){
                        float3 c=media((uv-stepUV*n)*crop).rgb;
                        shine+=max(0.,dot(c,float3(.21,.72,.07))-b.y);
                    }
                    col.rgb+=detail[5*j+2].rgb*shine*m*b.x/6.;
                }
            }
            if(effect==3)chroma.x+=.015*strength*sin(t*2.);
            [branch]if(any(abs(chroma)>.00001)){
                col.r=media((uv+chroma)*crop).r;
                col.b=media((uv-chroma)*crop).b;
            }
        }
        col.a*=opacity;
        col.rgb+=light;
        if(effect==2)col.rgb*=1.+sin(t*3.)*strength*.45;
        if(effect==5)col.rgb*=1.-saturate(dot(p,p)*strength*1.6);
        if(effect==6)col.rgb+=strength*(hash2(i.position.xy+frac(t))-.5)*.24;
        if(effect==7)col.rgb+=strength*pow(abs(sin(uv.x*15.+uv.y*7.+sin(t*.39))),4.)*(1.-uv.y)*.4;
    }
    return float4(saturate(col.rgb*tint),saturate(col.a*alpha));
}
