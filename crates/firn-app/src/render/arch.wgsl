// A ribbon of light from one flag of a gate to the other. Three strands weave
// over the run and swell with the music as the beat of the gate comes near.
// Their light runs the way the turn goes. Taken in time, the strands burst apart
// and fly on ahead of the skier. Missed, the arch goes grey and sinks.
// The feet rise steeply from the flags, and the rest stays above a skier's head:
// a lip or a box behind the gate has to show under it.
const ARCH_FOOT=1.9;

fn gateArch(index:u32) -> Glider {
    let gate=song.gates[index/6u];
    let g=gate[0];
    if g.z==0. {return Glider(vec4f(0.,0.,0.,1.),vec4f(0.),10u,1.);}
    let j=index%6u;
    let u=select(-1.,1.,j==1u || j==3u || j==5u);
    let v=select(0.,1.,j==2u || j>=4u);
    // The reward keeps the place of the last gate taken in time.
    let hit=song.reward.z>0. && abs(song.reward.y-g.y)<2.;
    let past=max(0.,song.body.z-g.y);
    let miss=select(smoothstep(0.,12.,past),0.,hit);
    // The next gate may come before this burst is over. Then the older one gives way.
    var next=0.;
    for(var i=0u;i<GATE_PAIRS;i++) {
        let other=song.gates[i];
        if other[0].y>g.y+2. {next=max(next,other[1].z);}
    }
    let won=select(0.,song.reward.w*(1.-.75*next),hit);
    // A gate is behind the camera at once, so what comes of it goes ahead.
    let ahead=select(2.5*min(1.,past),38.*song.reward.z,hit);
    let z=select(g.y,song.body.z+ahead,past>0.);
    let wide=g.z*select(1.,1.+1.6*song.reward.z,hit);
    let x=u*(wide+3.5);
    let h=ARCH_FOOT-1.+v*8.;
    let floor=mix(gate[1].y,gate[1].x,saturate(.5+.5*x/wide));
    // Lean towards the next gate. From afar that reads before the flags do.
    let way=gate[2].x;
    let lean=.55*way*max(0.,h-ARCH_FOOT)*(1.-min(1.,.5*past));
    let clip=onScreen(vec3f(g.x+x+lean,floor-.3*(z-g.y)+h,z)-frame.eye.xyz);
    // 0 to 1 is how near the beat is, from there to 2 the burst, below zero a miss.
    var mood=gate[1].z;
    if hit {mood=1.+won;} else if past>0. {mood=-miss-.001;}
    return Glider(clip,vec4f(x,h,g.w,mood),select(select(10u,11u,way>0.),12u,way<0.),wide);
}

// A soft line with no tail. A tail would tint the sky from edge to edge.
fn archLine(x:f32, width:f32) -> f32 {
    return exp(-x*x/(width*width));
}

// Light runs over the arch towards the next gate: 1 along x, -1 against it, or
// 0 for up from both feet.
fn archLight(uv:vec4f, wide:f32, away:f32, onward:f32) -> vec4f {
    let side=sign(uv.z);
    let won=max(0.,uv.w-1.);
    let miss=max(0.,-uv.w);
    let burst=step(1.,uv.w)*song.reward.z;
    let swell=select(saturate(uv.w),1.,uv.w<0.);
    let t=song.timing.x;
    let rise=(2.1+.8*swell+.25*song.timing.w+5.*burst)*(1.-.8*miss);
    let p=vec2f(uv.x/wide,(uv.y-ARCH_FOOT)/rise);
    // Squarer than an ellipse, so that the crown is broad and high.
    let a=abs(p);
    let sum=max(.000001,a.x*a.x*a.x+a.y*a.y*a.y);
    let q=pow(sum,1./3.);
    let slope=length(vec2f(a.x*a.x/wide,a.y*a.y/rise))/(q*q);
    // Metres from the arch, and how far along it from foot to foot with the turn.
    let off=(q-1.)/max(.001,slope);
    let along=.5+.5*side*p.x/q;
    let course=select(.5+.5*onward*p.x/q,.5-.5*a.x/q,onward==0.);
    let thin=max(.035+.03*swell,.0016*away);
    let weave=(.09+.2*swell+2.6*burst)*sqrt(max(0.,sin(3.14159*along)));
    // Most of the panel is empty air.
    if abs(off)>weave+11.*burst+1.2 {return vec4f(0.);}
    var light=vec3f(0.);
    var cover=0.;
    for(var i=0u;i<3u;i++) {
        let k=f32(i);
        let line=off-weave*sin(along*(8.+3.*k)-t*(2.1+.6*k)+2.1*k)-burst*(k-1.)*2.2;
        let run=.5+.5*sin(course*19.-t*11.-1.3*k);
        let lit=archLine(line,thin)*(.5+.7*run*run)+.12*archLine(line,.11+.13*swell);
        light+=archInk(side,k,along)*lit;
        cover+=lit;
    }
    let age=song.snare.x;
    let snare=song.snare.y*(1.-smoothstep(.2,.45,age))*archLine(along-2.6*age,.14);
    light=mix(light,snareInk()*cover,saturate(snare));
    // Sparks that the burst throws off, each on a way of its own.
    let cell=floor(along*26.);
    let way=fract(sin(cell*12.9898)*43758.547);
    let dot=vec2f((fract(along*26.)-.5)*wide*.12,off-burst*(2.+9.*way)+.3);
    let spark=archLine(length(dot),max(.07,.003*away))*won;
    light+=vec3f(1.,.94,.72)*spark;
    cover+=spark;
    var color=light/max(.001,cover);
    color=mix(color,vec3f(.3,.34,.42),smoothstep(0.,.15,miss));
    let foot=smoothstep(-.02,.1,p.y);
    let edge=1.-smoothstep(wide+2.3,wide+3.4,abs(uv.x));
    let power=select(.6+.6*swell,1.5*won,uv.w>=1.)*(1.-smoothstep(.45,1.,miss));
    return vec4f(color,min(.9,cover*power)*foot*edge);
}

fn archInk(side:f32, strand:f32, along:f32) -> vec3f {
    let sweep=.5+.5*sin(5.*along+1.9*strand-1.2*song.timing.x);
    let cool=mix(vec3f(.03,.34,1.25),vec3f(.62,.10,1.30),sweep);
    let warm=mix(vec3f(.02,1.05,.42),vec3f(.95,.86,.06),sweep);
    return select(warm,cool,side>0.);
}
