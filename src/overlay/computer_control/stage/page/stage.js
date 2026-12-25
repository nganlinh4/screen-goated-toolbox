// The stage: what the assistant writes and draws on the screen, around the orb.
// Coordinates here are CSS pixels of the page, which covers all monitors.
// Only buttons take clicks; everything else lets them through (see orb/touch.rs).
const Stage=(()=>{
  const root=document.createElement('div'); root.id='stage'; document.body.prepend(root);
  const items=new Map();           // id -> {el, kind, spec, parts, dx, dy, ...}
  const icons=JSON.parse(document.getElementById('stage-icons').textContent);
  const post=message=>window.ipc&&window.ipc.postMessage(JSON.stringify(message));
  const el=(name,cls,parent)=>{ const e=document.createElement(name); if(cls) e.className=cls; if(parent) parent.append(e); return e; };
  const icon=(e,name)=>{ e.innerHTML=icons[name]; return e; };       // our own downloaded symbols only
  const clamp=(v,a,b)=>Math.min(b,Math.max(a,v));
  const orb=()=>window.cc.where();

  // ---- calm places: a coarse map of how busy and how bright the screen is ----
  let map=null;                    // {x,y,w,h,cols,rows,busy[],light[]}
  function under(box){
    if(!map) return {busy:1,light:.5};
    const cx=map.w/map.cols, cy=map.h/map.rows;
    const from=(v,o,s,n)=>clamp(Math.floor((v-o)/s),0,n-1);
    let busy=0,light=0,min=1,max=0,n=0;
    for(let r=from(box.y,map.y,cy,map.rows);r<=from(box.y+box.h,map.y,cy,map.rows);r++)
      for(let c=from(box.x,map.x,cx,map.cols);c<=from(box.x+box.w,map.x,cx,map.cols);c++){
        const i=r*map.cols+c, l=map.light[i]/100; busy+=map.busy[i]/100; light+=l; min=Math.min(min,l); max=Math.max(max,l); n++; }
    return {busy:busy/n+(max-min)*.6, light:light/n};
  }
  const overlap=(a,b)=>Math.max(0,Math.min(a.x+a.w,b.x+b.w)-Math.max(a.x,b.x))*Math.max(0,Math.min(a.y+a.h,b.y+b.h)-Math.max(a.y,b.y));
  const taken=except=>{ const o=orb(), all=[{x:o.x-o.r*2,y:o.y-o.r*2,w:o.r*4,h:o.r*4}];
    for(const it of items.values()) if(it.id!==except&&it.box) all.push(...(it.parts?it.parts():[it.box]).map(b=>({x:b.x+it.dx,y:b.y+it.dy,w:b.w,h:b.h})));
    for(const spec of coming) if(spec.id!==except&&spec.box) all.push(spec.box);
    return all; };
  let coming=[];                   // marks of this message that are not drawn yet
  const shifted=it=>({x:it.box.x+it.dx,y:it.box.y+it.dy,w:it.box.w,h:it.box.h});

  /// The best spot for something of size w×h that is about `anchor`.
  function place(id,w,h,anchor,screen){
    const gap=14, a=anchor, spots=[], others=taken(id);
    const add=(x,y,cost)=>spots.push({x:clamp(x,screen.x+10,screen.x+screen.w-w-10),y:clamp(y,screen.y+10,screen.y+screen.h-h-10),cost});
    if(a){
      const mx=a.x+a.w/2-w/2, my=a.y+a.h/2-h/2;
      add(a.x+a.w+gap,my,0); add(a.x-w-gap,my,.05); add(mx,a.y+a.h+gap,.05); add(mx,a.y-h-gap,.08);
      for(const n of [2,3]){ add(mx,a.y-(h+gap)*n,.1*n); add(mx,a.y+a.h+gap+(h+gap)*(n-1),.1*n); }
      add(a.x+a.w+gap,a.y+a.h+gap,.2); add(a.x-w-gap,a.y-h-gap,.25); add(a.x+a.w+gap,a.y-h-gap,.25); add(a.x-w-gap,a.y+a.h+gap,.25);
      if(a.w>w*1.6&&a.h>h*3) for(const f of [.12,.5,.82]) add(mx,a.y+(a.h-h)*f,.35);     // room inside a large area
    } else {
      const o=orb();
      for(const fx of [.04,.3,.5,.7,.96]) for(const fy of [.08,.3,.55,.8]){
        const x=screen.x+(screen.w-w)*fx, y=screen.y+(screen.h-h)*fy;
        add(x,y,Math.hypot(x+w/2-o.x,y+h/2-o.y)/Math.hypot(screen.w,screen.h)*.5); }
    }
    let best=null;
    for(const s of spots){
      const box={x:s.x,y:s.y,w,h}, area=w*h;
      let cost=s.cost+under(box).busy*1.1+(a?overlap(box,a)/area*4:0);
      for(const other of others) cost+=overlap(box,other)/area*6;
      if(!best||cost<best.cost) best={...box,cost}; }
    return best;
  }

  // ---- the spark ----
  /// Fly from the orb to `from`, follow `along(t)` for `ms`, then fly home.
  function spark(from,along,ms,onstart){
    const s=el('i','spark',root), home=orb(), start=performance.now();
    const reach=clamp(Math.hypot(from.x-home.x,from.y-home.y)*.32,130,300), bend=((home.x*7+from.y)%2>1?1:-1)*.18;
    const arc=(a,b,t)=>{ const e=t*t*(3-2*t), k=Math.sin(Math.PI*e)*bend;
      return {x:a.x+(b.x-a.x)*e-(b.y-a.y)*k,y:a.y+(b.y-a.y)*e+(b.x-a.x)*k}; };
    let begun=false,last=from;
    const tick=now=>{
      const t=now-start; let p,scale=1;
      if(t<reach) p=arc(home,from,t/reach);
      else if(t<reach+ms){ if(!begun){ begun=true; onstart(); } p=last=along((t-reach)/ms); scale=.72; }
      else { if(!begun){ begun=true; onstart(); }
        const back=(t-reach-ms)/reach; if(back>=1){ s.remove(); return; }
        const h=orb(); p=arc(last,h,back); scale=1-.55*back; }
      s.style.transform=`translate(${p.x}px,${p.y}px) scale(${scale})`; requestAnimationFrame(tick); };
    tick(start);
  }

  // ---- items ----
  const makers={};                 // kind -> (item, spec, screen) => void; set by ink.js and notes.js
  function show(message){
    map=message.map||map;
    for(const id of message.clear||[]) id==='*'?clear():remove(id);
    const marks=(message.items||[]).filter(spec=>makers[spec.kind].marks);
    for(const spec of message.items||[]){
      coming=marks.filter(m=>m!==spec&&(!items.has(m.id)||items.get(m.id).spec!==m));
      // One that fails must not take the others with it.
      try{ draw(spec,message.screen); }
      catch(error){ remove(spec.id); post({type:'undrawn',id:spec.id,why:String(error)}); } }
    coming=[]; report();
  }
  function draw(spec,screen){
    const old=items.get(spec.id);
    if(old&&old.kind===spec.kind&&old.update){ old.update(spec,screen); settle(old,spec); return; }
    if(old) remove(spec.id);
    const item={id:spec.id,kind:spec.kind,spec,dx:0,dy:0,el:el('div','it',root)};
    items.set(spec.id,item); makers[spec.kind](item,spec,screen); settle(item,spec); }
  function settle(item,spec){
    item.dx=item.dy=0; item.el.classList.remove('follow'); item.el.style.transform='';
    clearTimeout(item.expiry);
    if(spec.stay) item.expiry=setTimeout(()=>remove(spec.id),spec.stay*1000); }
  function remove(id){ const it=items.get(id); if(!it) return;
    clearTimeout(it.expiry); if(it.stop) it.stop(); items.delete(id); if(hovered===id) uncross();
    it.el.classList.add('leaving'); setTimeout(()=>it.el.remove(),220); report(); }
  const clear=()=>{ for(const id of [...items.keys()]) remove(id); };
  /// Drawings leave before the assistant acts. A timer goes on.
  const clearMarks=()=>{ for(const [id,it] of [...items]) if(it.kind!=='timer') remove(id); };
  /// What an item is tied to moved by (dx,dy), or went out of sight.
  function follow(moves){ for(const m of moves){ const it=items.get(m.id); if(!it) continue;
      it.el.classList.toggle('away',!m.seen); it.away=!m.seen;
      if(m.seen){ it.dx=m.dx; it.dy=m.dy; it.el.classList.add('follow'); it.el.style.transform=`translate(${m.dx}px,${m.dy}px)`; } if(it.moved) it.moved(); }
    if(hovered&&moves.some(m=>m.id===hovered)) uncross(); setTimeout(report,130); }

  // ---- what takes clicks, and where hovering brings up the cross ----
  let hovered=null, cross=null, reported='';
  const rect=e=>{ const r=e.getBoundingClientRect(); return {x:r.x,y:r.y,w:r.width,h:r.height}; };
  function report(){
    const round=b=>[b.x,b.y,b.w,b.h].map(Math.round);
    const touch=[...root.querySelectorAll('button')].filter(b=>b.offsetParent&&!b.closest('.away,.leaving,#job:not(.on)')).map(b=>round(rect(b)));
    const cover=[...items.values()].filter(it=>it.box&&!it.away).map(it=>[...round(shifted(it)),it.id]);
    for(const it of items.values()) if(it.keys&&!it.away) touch.push(...it.keys().map(round));
    const o=orb(), typing=document.getElementById('cmd'), label=document.getElementById('job');
    const body=o.live?[[o.x-o.r*2.4,o.y-o.r*2.4,o.r*4.8,o.r*4.8].map(Math.round)]:[];
    if(o.live) touch.push([o.x-o.r*1.3,o.y-o.r*1.3,o.r*2.6,o.r*2.6].map(Math.round));
    if(typing.offsetParent!==null||typing.style.display==='block') touch.push(round(rect(typing)));
    if(label.classList.contains('on')) body.push(round(rect(label)));
    const talk=document.getElementById('speech'), words=talk.classList.contains('on')?round(rect(talk)):null;
    const message={type:'touch',touch,cover,orb:body,words}, key=JSON.stringify(message);
    if(key!==reported){ reported=key; post(message); } }
  function hover(id){ if(id===hovered) return; uncross(); const it=items.get(id); if(!it||!it.box) return;
    hovered=id; const b=shifted(it); cross=icon(el('button','cross',root),'close');
    cross.style.left=clamp(b.x-9,2,innerWidth-26)+'px'; cross.style.top=clamp(b.y-9,2,innerHeight-26)+'px';
    cross.onclick=()=>{ post({type:'closed',id}); remove(id); }; report(); }
  function uncross(){ if(cross) cross.remove(); cross=null; hovered=null; report(); }

  return {root,items,el,icon,clamp,orb,post,under,place,spark,makers,report,rect,show,clear,clearMarks,remove,follow,hover,uncross};
})();
