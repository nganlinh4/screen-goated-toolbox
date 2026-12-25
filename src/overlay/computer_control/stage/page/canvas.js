// Sketches: pictures that a second model paints live. They arrive tag by tag and
// go into a frame of their own that runs no code and loads nothing.
(()=>{
  const {root,items,el,makers,place,post,clamp,orb,report}=Stage;
  const PAPER=`<!doctype html><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<style>html,body{margin:0;background:transparent;overflow:hidden;color:#eef0f6;font:16px "Segoe UI",sans-serif;user-select:none}
body>svg{display:block;width:100%;height:100%;overflow:visible} body>div{box-sizing:border-box}
:where(svg *,div *){animation:appear .45s ease-out backwards} @keyframes appear{from{opacity:0}}
[data-say]{cursor:pointer} [data-say]:hover{filter:brightness(1.18)}</style><body>`;

  makers.sketch=(item,spec,screen)=>{
    const paper=item.paper=el('div','sketch',item.el), frame=el('iframe','',paper);
    frame.sandbox='allow-same-origin'; frame.tabIndex=-1;
    Object.assign(item,{frame,screen,run:0});
    item.update=(next,where)=>{ item.spec=next; item.screen=where; item.painter=item.painter||brush(item); fit(item); };
    item.keys=()=>[...frame.contentDocument.querySelectorAll('[data-say]')].map(k=>{ const r=k.getBoundingClientRect(); return {x:r.x+item.box.x+item.dx,y:r.y+item.box.y+item.dy,w:r.width,h:r.height}; });
    item.stop=()=>{ item.over=true; };
    lay(item,spec.width,spec.height); item.painter=brush(item);
  };

  /// Put paper of this size where the sketch belongs.
  function lay(item,w,h){
    const {spec,screen}=item;
    const at=spec.at?{x:clamp(spec.at.x-w/2,screen.x,screen.x+screen.w-w),y:clamp(spec.at.y-h/2,screen.y,screen.y+screen.h-h)}:place(item.id,w,h,spec.box,screen);
    Object.assign(item.paper.style,{left:at.x+'px',top:at.y+'px',width:w+'px',height:h+'px'}); item.box={x:at.x,y:at.y,w,h}; }

  /// The paper takes the shape of the picture inside the space it was given.
  function fit(item){
    const {spec,screen}=item, picture=item.frame.contentDocument.body?.firstElementChild; if(!picture) return;
    const view=picture.viewBox&&picture.viewBox.baseVal; let w=spec.width, h=spec.height;
    if(view&&view.width>0&&view.height>0){ const k=Math.min(w/view.width,h/view.height); w=view.width*k; h=view.height*k; }
    else { if(!item.box||Math.abs(item.box.w-w)>1) item.paper.style.width=w+'px'; h=clamp(picture.scrollHeight,40,screen.h*.9); }
    if(Math.abs(item.box.w-w)>1||Math.abs(item.box.h-h)>1||item.laid!==spec){ item.laid=spec; lay(item,w,h); } }

  /// More of the picture. Another run means that it starts from the beginning.
  Stage.paint=(id,run,tags)=>{
    const item=items.get(id); if(!item||!item.paper) return;
    const doc=item.frame.contentDocument;
    if(item.run!==run){ item.run=run; doc.open(); doc.write(PAPER);
      doc.addEventListener('click',e=>{ const key=e.target.closest('[data-say]'); if(key) post({type:'say',id,words:key.dataset.say.slice(0,200)}); }); }
    doc.write(tags); item.paper.classList.add('begun'); fit(item);
    const all=doc.body.querySelectorAll('svg *:not(defs):not(defs *),div *'); item.newest=all[all.length-1]; report(); };
  Stage.painted=id=>{ const item=items.get(id); if(!item||!item.paper) return;
    item.frame.contentDocument.close(); item.painter=null; fit(item); setTimeout(report,60); };

  /// The spark stays with the picture while it is painted: it circles while the
  /// painter thinks, then goes from shape to shape.
  function brush(item){
    const s=el('i','spark',root), home=orb(), turn={}; let x=home.x,y=home.y,last=performance.now();
    const tick=now=>{
      const dt=Math.min(60,now-last); last=now; const painting=item.painter===turn&&!item.over&&items.get(item.id)===item, o=orb(), b=item.box;
      let to=o, reach=0;
      if(painting){ to={x:b.x+b.w/2+item.dx,y:b.y+b.h/2+item.dy}; reach=18;
        const r=item.newest&&item.newest.isConnected&&item.newest.getBoundingClientRect();
        if(r&&r.width+r.height>0){ reach=clamp((r.width+r.height)/6,4,40); to={x:clamp(b.x+r.x+r.width/2,b.x,b.x+b.w)+item.dx,y:clamp(b.y+r.y+r.height/2,b.y,b.y+b.h)+item.dy}; } }
      else if(Math.hypot(o.x-x,o.y-y)<6){ s.remove(); return; }
      const k=1-Math.exp(-dt/110); x+=(to.x+Math.cos(now/130)*reach-x)*k; y+=(to.y+Math.sin(now/97)*reach-y)*k;
      s.style.transform=`translate(${x}px,${y}px)`; requestAnimationFrame(tick); };
    requestAnimationFrame(tick); return turn; }
})();
