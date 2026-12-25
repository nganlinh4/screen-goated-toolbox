// Marks drawn by hand: rings, boxes, arrows, underlines, highlights, crosses, free strokes.
(()=>{
  const {el,spark,makers,clamp}=Stage, NS='http://www.w3.org/2000/svg';
  const COLORS={red:'#ff4d5e',orange:'#ff9440',yellow:'#ffd23d',green:'#2fd27d',blue:'#3f93ff',purple:'#a06bff',pink:'#ff64ad',white:'#ffffff',black:'#15161d'};
  const own=c=>COLORS[c]||(/^#[0-9a-f]{6}$/i.test(c||'')?c:null);
  Stage.color=own;
  const make=(name,parent,attrs)=>{ const e=document.createElementNS(NS,name); for(const k in attrs) e.setAttribute(k,attrs[k]); if(parent) parent.append(e); return e; };
  let gradients=0;
  /// A hand is never exact: small, repeatable wobble from the item's id.
  const shaky=id=>{ let h=7; for(const c of id) h=(h*31+c.charCodeAt(0))>>>0; return ()=>((h=(h*1103515245+12345)>>>0)%1000)/500-1; };

  /// A smooth line through points.
  function curve(points){ if(points.length<3) return 'M'+points.map(p=>p.x.toFixed(1)+','+p.y.toFixed(1)).join('L');
    let d=`M${points[0].x},${points[0].y}`;
    for(let i=0;i<points.length-1;i++){ const a=points[Math.max(0,i-1)],b=points[i],c=points[i+1],e=points[Math.min(points.length-1,i+2)];
      d+=`C${(b.x+(c.x-a.x)/6).toFixed(1)},${(b.y+(c.y-a.y)/6).toFixed(1)} ${(c.x-(e.x-b.x)/6).toFixed(1)},${(c.y-(e.y-b.y)/6).toFixed(1)} ${c.x.toFixed(1)},${c.y.toFixed(1)}`; }
    return d; }
  /// Around something long, like a line of text: a loose loop with round ends.
  function pill(b,w){ const g=clamp(b.h*.3,6,14), l=b.x-g,t=b.y-g,m=b.y+b.h+g,r=b.x+b.w+g, k=Math.min((m-t)/2,26), p=[], j=()=>w()*1.7;
    const side=(x0,y0,x1,y1)=>{ for(let i=0;i<=5;i++) p.push({x:x0+(x1-x0)*i/5+j()*.4,y:y0+(y1-y0)*i/5+j()}); };
    const bend=(cx,cy,a)=>{ for(let i=1;i<=3;i++){ const q=a+i/4*Math.PI/2; p.push({x:cx+Math.cos(q)*k,y:cy+Math.sin(q)*k}); } };
    side(l+k*1.6,t,r-k,t); bend(r-k,t+k,-Math.PI/2); if(m-t>2*k+4) p.push({x:r,y:(t+m)/2}); bend(r-k,m-k,0);
    side(r-k,m,l+k,m); bend(l+k,m-k,Math.PI/2); if(m-t>2*k+4) p.push({x:l,y:(t+m)/2}); bend(l+k,t+k,Math.PI); p.push({x:l+k,y:t-3},{x:l+k*3,y:t-5}); return curve(p); }
  const shapes={
    ring(b,w){ if(b.w>b.h*3.2) return [pill(b,w)];
      const p=[],cx=b.x+b.w/2,cy=b.y+b.h/2,rx=b.w/2+clamp(b.w*.12,8,26),ry=b.h/2+clamp(b.h*.2,8,22);
      for(let i=0;i<=15;i++){ const a=-2.1+i/14*Math.PI*2, k=1+w()*.025+(i>13?.05:0); p.push({x:cx+Math.cos(a)*rx*k,y:cy+Math.sin(a)*ry*k}); }
      return [curve(p)]; },
    box(b,w){ const g=6,l=b.x-g,t=b.y-g,r=b.x+b.w+g,m=b.y+b.h+g, j=()=>w()*1.6;
      return [`M${l+j()},${t+j()}L${r+j()},${t+j()}L${r+j()},${m+j()}L${l+j()},${m+j()}L${l+j()},${t-3}`]; },
    underline(b,w){ const y=b.y+b.h+4,p=[]; for(let i=0;i<=4;i++) p.push({x:b.x-4+(b.w+8)*i/4,y:y+w()*1.8}); return [curve(p)]; },
    cross(b,w){ const s=clamp(Math.min(b.w,b.h)*.42,10,60),x=b.x+b.w/2,y=b.y+b.h/2;
      return [`M${x-s},${y-s+w()*3}L${x+s},${y+s+w()*3}`,`M${x+s},${y-s+w()*3}L${x-s},${y+s+w()*3}`]; },
    arrow(b,w,from){ // from an open side of the target, or from `from`, to its edge
      const cx=b.x+b.w/2,cy=b.y+b.h/2; const f=from||away(b), a=Math.atan2(cy-f.y,cx-f.x);
      const k=Math.min(Math.abs((b.w/2+9)/Math.cos(a)||1e9),Math.abs((b.h/2+9)/Math.sin(a)||1e9));
      const t={x:cx-Math.cos(a)*k,y:cy-Math.sin(a)*k}, len=Math.hypot(t.x-f.x,t.y-f.y), bow=len*.14*(w()>0?1:-1);
      const m={x:(f.x+t.x)/2-Math.sin(a)*bow,y:(f.y+t.y)/2+Math.cos(a)*bow}, e=Math.atan2(t.y-m.y,t.x-m.x), h=clamp(len*.2,11,24);
      const wing=s=>`${(t.x-Math.cos(e+s*.5)*h).toFixed(1)},${(t.y-Math.sin(e+s*.5)*h).toFixed(1)}`;
      return [`M${f.x},${f.y}Q${m.x},${m.y} ${t.x},${t.y}`,`M${wing(1)}L${t.x},${t.y}L${wing(-1)}`]; },
    line(b,w,from){ const t={x:b.x+b.w/2,y:b.y+b.h/2}; return from?[`M${from.x},${from.y}L${t.x},${t.y}`]:[]; },
  };
  const away=b=>{ const o=Stage.orb(), cx=b.x+b.w/2, cy=b.y+b.h/2, a=Math.atan2(cy-o.y,cx-o.x)||.7, d=110+Math.max(b.w,b.h)/2;
    return {x:clamp(cx-Math.cos(a)*d,20,innerWidth-20),y:clamp(cy-Math.sin(a)*d,20,innerHeight-20)}; };

  /// Words of a mark stand beside it. They belong to the mark: one item, one cross.
  function label(item,spec,screen,gap){ if(!spec.text) return null;
    const b=spec.box, words={id:item.id,el:item.el}; makers.note(words,{...spec,at:null,size:'label',look:'bubble',color:null,box:{x:b.x-gap,y:b.y-gap,w:b.w+gap*2,h:b.h+gap*2}},screen);
    item.words=words; return words.box; }
  /// A thin line to words that found their place only farther away.
  function leader(item,words,mark){ const middle=b=>({x:b.x+b.w/2,y:b.y+b.h/2}), a=nearest(words,middle(mark)), b=nearest(mark,a);
    if(Math.hypot(a.x-b.x,a.y-b.y)<16) return;
    const svg=make('svg',null,{class:'mark leader',width:1,height:1}); item.el.prepend(svg); make('path',svg,{d:`M${a.x},${a.y}L${b.x},${b.y}`}); }
  const both=(a,b)=>{ if(!b) return a; const x=Math.min(a.x,b.x), y=Math.min(a.y,b.y); return {x,y,w:Math.max(a.x+a.w,b.x+b.w)-x,h:Math.max(a.y+a.h,b.y+b.h)-y}; };
  const nearest=(b,p)=>({x:clamp(p.x,b.x-6,b.x+b.w+6),y:clamp(p.y,b.y-6,b.y+b.h+6)});
  /// A mark with its words. An arrow without a start begins at them.
  const marked=(name,make,gap)=>{ makers[name]=(item,spec,screen)=>{
    const words=label(item,spec,screen,gap), middle={x:spec.box.x+spec.box.w/2,y:spec.box.y+spec.box.h/2};
    make(item,name==='arrow'&&words&&!spec.from?{...spec,from:nearest(words,middle)}:spec);
    const mark=item.box; if(words){ if(name!=='arrow') leader(item,words,mark); item.parts=()=>[mark,words]; item.box=both(mark,words); }
    const stop=item.stop; item.stop=()=>{ if(stop) stop(); if(item.words) item.words.stop(); }; }; makers[name].marks=true; };

  function draw(item,spec,paths,width){
    const svg=make('svg',item.el,{class:'mark',width:1,height:1}), color=own(spec.color); let paint=color;
    if(!color){ const id='g'+(++gradients), b=spec.box, g=make('linearGradient',svg,{id,gradientUnits:'userSpaceOnUse',x1:b.x,y1:b.y,x2:b.x+Math.max(b.w,60),y2:b.y+Math.max(b.h,60)});
      ['--ink-a','--ink-b','--ink-c'].forEach((v,i)=>make('stop',g,{offset:i/2,style:`stop-color:var(${v})`})); paint=`url(#${id})`; }
    const strokes=paths.map(d=>make('path',svg,{d,stroke:paint,'stroke-width':width})), lengths=strokes.map(p=>p.getTotalLength()), all=lengths.reduce((a,b)=>a+b,0)||1;
    strokes.forEach((p,i)=>{ p.style.strokeDasharray=lengths[i]+1; p.style.strokeDashoffset=lengths[i]+1; });
    const bounds=svg.getBBox(); item.box={x:bounds.x-6,y:bounds.y-6,w:bounds.width+12,h:bounds.height+12};
    const at=t=>{ let left=all*t; for(let i=0;i<strokes.length;i++){ if(left<=lengths[i]||i===strokes.length-1) return [i,Math.min(left,lengths[i])]; left-=lengths[i]; } };
    const ms=clamp(all*.55,180,650);
    // What the hands touch is ringed at once, without the spark flying there.
    if(spec.quick){ strokes.forEach((p,i)=>{ p.style.transition='stroke-dashoffset .22s ease-out'; p.getBoundingClientRect(); p.style.strokeDashoffset=0; }); return; }
    spark(strokes[0].getPointAtLength(0),t=>{ const [i,l]=at(t); for(let k=0;k<i;k++) strokes[k].style.strokeDashoffset=0;
      strokes[i].style.strokeDashoffset=lengths[i]-l; return strokes[i].getPointAtLength(l); },ms,()=>{});
    item.finish=setTimeout(()=>strokes.forEach(p=>p.style.strokeDashoffset=0),ms+320); item.stop=()=>clearTimeout(item.finish);
  }
  const weight=spec=>({small:2.5,normal:4,big:7,huge:12})[spec.size]||4;
  for(const kind in shapes) marked(kind,(item,spec)=>draw(item,spec,shapes[kind](spec.box,shaky(spec.id),spec.from),weight(spec)),{arrow:64,ring:20,line:20}[kind]||8);
  makers.pen=(item,spec)=>draw(item,spec,spec.strokes.map(curve),weight(spec));
  marked('highlight',(item,spec)=>{ const b=spec.box, svg=make('svg',item.el,{class:'mark',width:1,height:1});
    const p=make('path',svg,{d:`M${b.x-4},${b.y+b.h/2}L${b.x+b.w+4},${b.y+b.h/2}`,stroke:own(spec.color)||'#ffd23d','stroke-width':b.h+6,'stroke-opacity':.38});
    p.style.strokeLinecap='butt'; const n=b.w+8; p.style.strokeDasharray=n; p.style.strokeDashoffset=n; item.box={x:b.x-4,y:b.y-3,w:b.w+8,h:b.h+6};
    spark({x:b.x,y:b.y+b.h/2},t=>{ p.style.strokeDashoffset=n*(1-t); return {x:b.x+b.w*t,y:b.y+b.h/2}; },clamp(b.w*.8,160,420),()=>{});
    const end=setTimeout(()=>p.style.strokeDashoffset=0,760); item.stop=()=>clearTimeout(end); },4);
  marked('dot',(item,spec)=>{ const b=spec.box, r=({small:5,normal:8,big:14,huge:26})[spec.size]||8, svg=make('svg',item.el,{class:'mark',width:1,height:1});
    make('circle',svg,{cx:b.x+b.w/2,cy:b.y+b.h/2,r,fill:own(spec.color)||'var(--ink-b)'}); item.box={x:b.x+b.w/2-r,y:b.y+b.h/2-r,w:r*2,h:r*2}; },4);
  // One veil over the screen, with a hole for every spotlight.
  const lit=new Set(); let veil=null;
  function shade(){
    if(!lit.size){ if(veil){ const old=veil; veil=null; old.classList.remove('on'); setTimeout(()=>old.remove(),300); } return; }
    if(!veil){ const sheet=veil=make('svg',Stage.root,{class:'veil'}); Stage.root.prepend(sheet); make('path',sheet,{'fill-rule':'evenodd'}); requestAnimationFrame(()=>sheet.classList.add('on')); }
    let d=`M0,0H${innerWidth}V${innerHeight}H0Z`;
    for(const it of lit){ if(it.away) continue; const b=it.hole, x=b.x+it.dx, y=b.y+it.dy, r=Math.min(18,b.w/2,b.h/2);
      d+=`M${x+r},${y}h${b.w-2*r}a${r},${r} 0 0 1 ${r},${r}v${b.h-2*r}a${r},${r} 0 0 1 ${-r},${r}h${2*r-b.w}a${r},${r} 0 0 1 ${-r},${-r}v${2*r-b.h}a${r},${r} 0 0 1 ${r},${-r}Z`; }
    veil.firstChild.setAttribute('d',d); }
  marked('spotlight',(item,spec)=>{ const b=spec.box; item.hole=item.box={x:b.x-10,y:b.y-10,w:b.w+20,h:b.h+20};
    lit.add(item); item.moved=shade; item.stop=()=>{ lit.delete(item); shade(); }; shade(); },12);
})();
