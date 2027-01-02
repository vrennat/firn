// The lip and the landing, each a line across the snow. Two lights run in along
// it and meet when the skis get there. The lip is one warm bar with wedges, the
// landing two mint lines with round lights, so that they differ without colour.
const SIGN_RUN=1.2; // Seconds that the lights take from the ends to the middle.

// Colour, and how far to take the music's own lines back around it.
fn jumpSigns(p:vec2f,foot:f32) -> vec4f {
    var sum=vec4f(0.);
    for (var i=0u;i<2u;i++) {
        let at=song.signs[i][0];
        let half=song.signs[i][1].x;
        let unsure=song.signs[i][1].y;
        let x=abs(p.x-at.x);
        let y=abs(p.y-at.y);
        if at.w<=0. || x>half+4. || y>16.+unsure {continue;}
        let quiet=at.w*(1.-smoothstep(5.,16.+unsure,y))*(1.-smoothstep(half,half+4.,x));
        let ends=1.-smoothstep(half-.5,half+.5,x);
        let near=1.-saturate(at.z/SIGN_RUN);
        let met=1.-smoothstep(0.,.1,at.z);
        // With reduced motion nothing runs. The line alone gets brighter.
        let moving=step(.5,song.prism.y);
        let u=x-half*(1.-near);
        var bar=0.;
        var light=0.;
        var ink=vec3f(1.5,.62,.13);
        if i==0u {
            // Broad while it is far away and almost edge on, slim underfoot.
            let wide=.16+min(.45,2.5*foot);
            bar=1.-smoothstep(wide,wide+.14+foot,y);
            light=smoothstep(-.1-foot,.1,u)*(1.-smoothstep(3.2,3.8,u))
                *(1.-smoothstep(-.1,.1+foot,y-.2-.5*max(u,0.)));
        } else {
            ink=vec3f(.2,1.35,.72);
            bar=1.-smoothstep(.1+.15*unsure,.24+.55*unsure+foot,abs(y-.9-.4*unsure));
            bar/=1.+.3*unsure;
            light=1.-smoothstep(1.,1.25+foot,length(vec2f(u,y)));
        }
        let level=mix(.1+.9*near*near,.34+.5*met,moving);
        sum+=vec4f(ink*min(bar*ends*level+light*ends*moving*.8,.85)*at.w,0.);
        sum.w=max(sum.w,quiet);
    }
    return sum;
}
