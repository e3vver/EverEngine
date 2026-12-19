struct PassData {float4 a; float4 b;};
cbuffer Params : register(b0) {
    float2 center; float2 extent;
    float angle; float alpha; float kind; float style;
    float seconds; float aspect; float speed; float seed;
    float3 tint; float strength;
    float2 crop; float effect; float screenRatio;
    float radius; float heading; float spread; float height;
    float count; float2 cursor; float spawn;
    PassData passes[8];
    float2 life; float minSize; float drag;
    float2 offset; float2 gravity; float4 velocity;
    float2 fade; float2 oscillation;
    float4 colorFrom; float4 colorTo;
};
Texture2D masks[8]:register(t3);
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
            float cycle=t/lifetime+hash(key+3.);
            float u=frac(cycle),age=u*lifetime;
            float k=key+floor(cycle)*123.1;
            float2 launch=float2(hash(k+4.),hash(k+5.));
            if(spawn==2)launch=.5+.5*sqrt(launch.y)*rotate(float2(1,0),launch.x*6.28318);
            float2 v=lerp(velocity.xy,velocity.zw,float2(hash(k+6.),hash(k+7.)));
            float travel=drag>.0001?(1.-exp(-drag*age))/max(.0001,drag):age;
            float2 pos=offset+(launch-.5)*extent*spread/30.+rotate(v*travel+gravity*age*travel*.5,heading);
            pos+=sin(float2(0,1.57)+key+age*oscillation.y*6.28318)*oscillation.x;
            float size=radius*lerp(minSize,1.,hash(k+8.));
            float2 shape=(uv*2.-1.)*float2(1./screenRatio,1.)*size/1080.;
            if(style==1)shape=rotate(shape*float2(.35,2.3),.45);
            if(style==2)shape*=float2(.09,1.);
            pointPos=pos+shape;
            float opacity=saturate(u/max(.001,fade.x))*saturate((1.-u)/max(.001,fade.y));
            if(colorTo.w>0)opacity*=.55+.45*sin(age*lerp(colorFrom.w,colorTo.w,r)*6.28318+key);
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

float3 sky(float2 uv,float t) {
    float2 q=uv;
    float3 col=lerp(float3(.018,.035,.092),float3(.16,.27,.39),q.y*q.y);
    float mist=noise(q*float2(5.,3.)+t*.13);
    col+=.064*mist*float3(.4,.65,1.);
    [unroll] for(int i=0;i<3;i++){
        float x=q.x+q.y*(.22+.055*i)+i*.24-.1;
        float w=sin(x*6.6+t*.36+i*1.1);
        float band=.42+.15*w+.062*sin(x*11.-t*.21+i*.46)+.026*sin(x*18.+t*.42)+i*.062;
        float dy=band-q.y;
        float threads=noise(float2(x*155.,t*.38+i));
        float glow=exp(-abs(dy)*8.2)*smoothstep(-.02,.08,dy);
        float halo=exp(-abs(dy)*10.);
        float3 hue=lerp(float3(.015,.94,.76),float3(.43,.18,1.),saturate(.31+.5*w+dy*2.+.14*i));
        float striation=(.38+.62*threads)*(.72+.28*sin(x*64.+t*.4));
        col+=hue*(glow*(.60+striation)+.18*halo+.17*exp(-abs(dy)*53.))*(.48+.38*sin(4.+x*8.+t*.23+i));
    }
    col+=float3(.32,.23,.37)*exp(-abs(q.y-.775)*13.);
    float x=uv.x*aspect;
    float ridge=.83-.22*abs(uv.x-.52)-.095*noise(float2(x*5.,.8))-.024*noise(float2(x*32.,8.))-.006*noise(float2(x*215.,1.));
    float low=.895-.21*abs(uv.x-.62)-.115*noise(float2(x*4.3,1.1))-.036*noise(float2(x*17.,3.))-.011*noise(float2(x*106.,.3));
    if(q.y>ridge) col=lerp(float3(.125,.153,.24),float3(.045,.065,.13),saturate((q.y-ridge)*10.));
    if(q.y>low) col=float3(.012,.024,.052)+.022*mist;
    if(q.y>.844) {
        float wave=noise(float2(x*9.,q.y*360.-t));
        float light=saturate(1.-abs(q.x-.48)*2.);
        col=lerp(float3(.05,.074,.13),float3(.24,.35,.43),pow(light,2.)*wave);
        col*=exp(-12.*(q.y-.844));
    }
    return col;
}
float3 eclipse(float2 p,float t) {
    p.x-=.10;p.y+=.018;
    float r=length(p);
    float phi=atan2(p.y,p.x);
    float rays=fbm(float2(cos(phi),sin(phi))*5.7+t*.18);
    float dist=abs(r-.305);
    float horizon=exp(-abs(p.y+.015)*16.);
    float light=pow(saturate(.55+.55*cos(phi+2.44+t*.13)),3.);
    float3 orange=float3(1.,.365,.116);
    float3 col=float3(.034,.019,.028)+orange*.06*rays;
    col+=orange*(.17+.84*light)*exp(-dist*6.)*(.44+rays);
    col+=float3(1.,.69,.34)*pow(rays,2.)*exp(-dist*23.);
    col+=orange*.38*horizon;
    if(r<.305) col=float3(.011,.009,.018)+orange*light*.1*exp(-dist*75.);
    col+=float3(1.,.73,.46)*(.5+light*3.)*exp(-dist*375.);
    col+=orange*light*exp(-dist*42.);
    return col;
}
float3 satin(float2 p,float t) {
    float v=p.y+.33*p.x+.13*sin(p.x*3.+t*.37);
    float3 col=float3(.044,.045,.066);
    [unroll] for(int i=0;i<6;i++) {
        float f=(5-i)*.19;
        float d=v+.23*sin(p.x*3.2+f+t*.21)+.063*sin(p.x*7.+t*.28+f*.75)+f-.52;
        float k=exp(-abs(d)*9.);
        float3 silk=lerp(float3(.23,.36,.78),float3(1.,.77,.92),.5+.5*sin(p.x*3.+i+t*.27));
        col=lerp(col,silk*(.17+.68*k)+.16*k*k*k,smoothstep(-.012,.003,d));
        col+=silk*.22*exp(-abs(d)*80.);
    }
    return col;
}
float3 desert(float2 p,float t) {
    float sun=length(p-float2(.21,-.16));
    float3 col=lerp(float3(.79,.33,.31),float3(1.,.83,.56),p.y+.6);
    col+=.27*exp(-sun*4.)+.4*saturate((.111-sun)*800.);
    [unroll]for(int i=0;i<6;i++){
        float d=p.y-.075*i+.063+.093*sin(p.x*4.+i*1.7+t*.22)+.04*sin(p.x*7.+t*.17+i);
        if(d>0.)col=lerp(float3(.89,.41,.26),float3(.14,.069,.17),i*.152)*(.67+.34*exp(-d*7.));
    }
    return col;
}
float3 clouds(float2 p,float t) {
    p=p*2.+float2(.14*t,.06*t);
    float f=fbm(p+fbm(p*1.5-t*.14)*2.);
    float3 col=lerp(float3(.036,.047,.085),float3(.39,.21,.76),smoothstep(.20,.64,f));
    return lerp(col,float3(1.,.74,.94),smoothstep(.62,.86,f));
}
float2 readMask(int n,float2 uv){
    float2 m=0.;
    [unroll]for(int j=0;j<8;j++){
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
            float q=atan2(uv.y+.1,1.1-uv.x);
            float ray=noise(float2(q*40.*b.y,time));
            light+=float3(.65,.9,1.)*b.x*pow(saturate(ray+b.z*.3),3.)*saturate(1.-uv.y);
        }
    }
}
float4 media(float2 uv){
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
            [branch]if(style==0) col.rgb=sky(uv,t);
            else if(style==1) col.rgb=eclipse(p,t);
            else if(style==2) col.rgb=satin(p,t);
            else if(style==3) col.rgb=desert(p,t);
            else if(style==5)col=float4(.65,.9,1.,light.b*.55);
            else col.rgb=clouds(p,t);
            col.rgb+=(hash2(i.position.xy)-.5)*.009;
        }else{
            col=media(uv*crop);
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
