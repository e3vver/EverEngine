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

float3 rainbow(float x){
    return .54+.46*cos(6.283185*(x+float3(.0,.67,.34)));
}
float3 spectrum(float2 p,float t){
    float2 m=cursor*float2(aspect,1.);
    float d=distance(p,m);
    float warp=exp(-6.*d*d);
    p.y-=.10*warp*sin(15.*d-t*2.)+m.y*.4*warp;
    p.x+=.035*warp*cos(t*1.5+17.*d);
    float u=.33*p.x-t*.066;
    float3 c=float3(.012,.008,.046)+rainbow(u+.2)*(.025+.12*warp);
    [unroll]for(int i=0;i<7;i++){
        float f=i/6.;
        float x=p.x+.13*f;
        float y=.146*sin(3.55*x+t*.54+f*1.57)+.069*cos(6.8*x-t*.79+2.35*f);
        y+=.035*sin(11.*x-t*.66+f*2.)+(.36*f-.18)*(.66+.34*cos(t*.62+3.*x));
        float r=p.y-y;
        float3 hue=rainbow(.33*x+.75*f+.25+t*.051+.09*warp);
        hue*=hue;
        float halo=exp(-abs(r)*19.);
        float edge=exp(-abs(r)*346.);
        float filaments=pow(saturate(.5+.5*cos(r*580.+12.*x+t*1.8)),7.);
        float ribbon=exp(-abs(r-.009)*64.);
        c=lerp(c,hue*.26,smoothstep(.002,-.002,r)*ribbon*.34);
        c+=hue*(halo*.22+edge*1.8+ribbon*(.45+.23*filaments))+.44*edge;
    }
    float2 g=rotate(p,-.45)*float2(5.,29.);
    g.x+=t*1.7;
    float h=hash2(floor(g));
    float2 cell=frac(g)-.5;
    c+=rainbow(h+u)*smoothstep(.72,1.,h)*exp(-abs(cell.y)*32.-abs(cell.x)*9.)*.65;
    return 1.-exp(-c*(1.15+strength));
}
float3 orbit(float2 p,float t){
    p=rotate(p,.245);
    float r=length(p);
    float a=atan2(p.y,p.x);
    float3 ember=float3(1.,.251,.065), ice=float3(.25,.36,1.);
    float3 c=float3(.008,.009,.025)+ice*pow(saturate(.76-r*.69),2.)*.26;
    float haze=fbm(rotate(p,1.)*float2(1.7,6.)+t*.036);
    c+=lerp(ice,ember,saturate(p.x+.5))*haze*haze*.28;
    float2 q=p;
    q.y+=.14*exp(-abs(p.x)*4.7);
    float disk=length(q*float2(.85,5.));
    float bands=noise(float2(disk*125.,t*.11));
    float plume=.38+.62*noise(float2(p.x*11.+t*.42,disk*20.));
    c+=ember*pow(saturate(1.-disk),3.)*bands*(1.+strength*2.);
    float rim=abs(r-.205);
    float corona=fbm(rotate(p/max(r,.001),t*.115)*3.1+r*17.);
    c+=lerp(ember,ice,.43+.39*cos(a+.73))*exp(-rim*10.)*(.23+corona*1.3);
    c*=smoothstep(.2,.206,r);
    c+=float3(1.,.77,.57)*exp(-rim*410.)*(.65+corona);
    c+=ember*exp(-rim*92.)*(.5+cos(a+1.6)*.45);
    float y=p.y-.035-.022*exp(-p.x*p.x*20.)-.003*sin(p.x*13.+t*.4);
    float beam=exp(-abs(y)*36.)*exp(-abs(p.x)*2.8);
    float streak=noise(float2(p.x*4.+t*.48,y*430.));
    c+=ember*beam*(.62+1.46*plume+streak);
    c+=float3(1.,.85,.56)*exp(-abs(y)*195.-abs(p.x)*2.45)*(1.6+streak);
    return 1.-exp(-c*1.44);
}
float3 mercury(float2 p,float t){
    float2 m=cursor*float2(aspect,1.);
    float2 delta=p-m;
    float d=length(delta);
    float2 q=rotate(p,.5+.18*sin(t*.2))*2.4;
    q+=delta/(d+.03)*exp(-3.8*d)*sin(d*31.-t*3.)*(.18+.48*strength);
    [unroll]for(int i=1;i<=4;i++){
        float f=i;
        q+=.72/f*sin(q.yx*(1.36+.42*f)+float2(.8,-.4)*t*.52+f*1.68);
        q=rotate(q,.6);
    }
    float phase=q.x*2.7+sin(q.y*3.1+t*.3);
    float z=.5+.5*sin(phase);
    float3 c=lerp(float3(.018,.021,.039),float3(.26,.34,.52),pow(z,3.2));
    c+=float3(.76,.87,1.)*exp(-abs(z-.93)*18.);
    c+=float3(.77,.55,.44)*exp(-abs(z-.41)*21.)*smoothstep(-.8,.7,q.y);
    c+=rainbow(q.y*.21+t*.03)*.16*exp(-abs(z-.72)*8.);
    c+=float3(.27,.58,1.)*exp(-d*6.)*(.65+.35*sin(phase));
    return c*(1.-.33*dot(p,p));
}
float3 evening(float2 p,float t){
    p.y+=.09;
    float2 q=p;
    float water=smoothstep(.193,.197,q.y);
    float ripples=noise(float2(q.x*14.+t*.3,q.y*255.-t*.87));
    if(p.y>.195){q.y=.39-p.y+.033*(ripples-.5);q.x+=.03*(ripples-.5);}
    float3 c=lerp(float3(.086,.08,.28),float3(.89,.34,.41),smoothstep(-.47,.05,q.y));
    c=lerp(c,float3(1.,.68,.37),smoothstep(-.12,.21,q.y));
    float sun=length(q-float2(.17,-.017));
    c+=float3(1.,.54,.23)*.75*exp(-sun*7.);
    c=lerp(c,float3(1.,.955,.765),1.-smoothstep(.094,.096,sun));
    float fog=fbm(q*float2(2.,16.)+float2(-t*.042,.1));
    c+=float3(.34,.19,.2)*smoothstep(.49,.83,fog);
    [unroll]for(int i=0;i<4;i++){
        float f=i;
        float x=q.x*(3.25+f*.42)+f*5.7;
        float ridge=.056+f*.066-.164*noise(float2(x,f*3.))-.034*noise(float2(x*4.3,f))-.011*noise(float2(x*29.,.1));
        ridge+=.115*exp(-abs(q.x-.145)*5.5)-.085*abs(q.x);
        float3 peak=lerp(float3(.64,.247,.32),float3(.067,.041,.134),f/3.);
        peak+=float3(.26,.115,.08)*exp(-abs(q.x-.17)*5.)+.07*saturate((q.y-ridge)*10.);
        c=lerp(c,peak,smoothstep(ridge-.002,ridge+.001,q.y));
    }
    c=lerp(c,c*float3(.69,.64,.85)+.028*ripples,water);
    c+=float3(1.,.58,.26)*water*exp(-abs(p.x-.17)*11.)*smoothstep(.59,.87,ripples);
    return c;
}
float3 jade(float2 p,float t){
    float2 q=rotate(p,-.57)*2.35;
    q.y+=.36*sin(q.x*1.46+t*.24);
    float a=fbm(q+float2(t*.103,-t*.048));
    float b=fbm(q*1.5+2.3*a-float2(.11,.07)*t);
    float cloud=fbm(q*1.75+float2(2.4*a,2.7*b)+t*.048);
    float v=.56*cloud+.29*b+.15*a-.19*abs(q.y);
    float3 c=lerp(float3(.005,.017,.041),float3(.014,.22,.249),smoothstep(.015,.43,v));
    c=lerp(c,float3(.205,.813,.66),smoothstep(.39,.66,v));
    c+=float3(.77,.82,.59)*smoothstep(.54,.89,v)*(.67+strength);
    c+=float3(.57,.34,.12)*exp(-abs(v-.51)*21.)*b;
    return c;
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
            [branch]if(style==0) col.rgb=spectrum(p,t);
            else if(style==1) col.rgb=orbit(p,t);
            else if(style==2) col.rgb=mercury(p,t);
            else if(style==3) col.rgb=evening(p,t);
            else if(style==5)col=float4(.65,.9,1.,light.b*.55);
            else col.rgb=jade(p,t);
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
