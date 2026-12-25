// Written things: notes, checklists, choices and timers.
(()=>{
  const {el,icon,spark,makers,under,place,post,clamp,report}=Stage;

  /// Text to lines: "- [x] done", "- point", or plain. Never treated as markup.
  const parse=text=>String(text||'').split('\n').map(raw=>{
    const task=/^\s*[-*]\s*\[( |x|X)\]\s*(.*)$/.exec(raw), point=/^\s*[-*•]\s+(.*)$/.exec(raw);
    return task?{kind:'task',ticked:task[1]!==' ',text:task[2]}:point?{kind:'point',text:point[1]}:{kind:'',text:raw}; });
  function fill(e,line,was){
    e.className='line'+(line.kind?' '+line.kind:'')+(line.ticked?' ticked':'')+(e.classList.contains('shown')?' shown':''); e.textContent='';
    line.text.split(/\*\*(.+?)\*\*/).forEach((t,i)=>{ if(t) (i%2?el('b','',e):e).append(t); });
    if(!line.text) e.append('\u200b');
    if(line.ticked) icon(el('span','tick',e),'check_small');
    if(was&&JSON.stringify(was)!==JSON.stringify(line)){ e.classList.remove('fresh'); void e.offsetWidth; e.classList.add('fresh'); } }

  function dress(item,spec,screen){
    const note=item.note, wanted=spec.look||'auto';
    const probeSize=note.getBoundingClientRect();
    const probeAt=spec.at?{x:clamp(spec.at.x-probeSize.width/2,screen.x+6,screen.x+screen.w-probeSize.width-6),y:clamp(spec.at.y-probeSize.height/2,screen.y+6,screen.y+screen.h-probeSize.height-6),w:probeSize.width,h:probeSize.height}
      :place(spec.id,probeSize.width,probeSize.height,spec.box,screen);
    const back=under(probeAt), calm=back.busy<.16&&(back.light<.3||back.light>.68);
    const bare=item.chips?false:wanted==='plain'?true:wanted==='bubble'?false:(item.bare!==undefined?item.bare:calm);
    item.bare=bare;
    note.classList.toggle('bubble',!bare); note.classList.toggle('bare',bare);
    note.classList.toggle('dark',bare&&back.light>.5); note.classList.toggle('light',bare&&back.light<=.5);
    const size=note.getBoundingClientRect();
    const at=spec.at?{x:clamp(spec.at.x-size.width/2,screen.x+6,screen.x+screen.w-size.width-6),y:clamp(spec.at.y-size.height/2,screen.y+6,screen.y+screen.h-size.height-6),w:size.width,h:size.height}
      :place(spec.id,size.width,size.height,spec.box,screen);
    note.style.left=at.x+'px'; note.style.top=at.y+'px'; note.style.color=Stage.color(spec.color)||'';
    item.box={x:at.x,y:at.y,w:size.width,h:size.height}; }

  function write(item,spec,screen){
    const note=item.note=el('div','note bubble '+(spec.size||'normal'),item.el), body=el('div','',note);
    item.lines=parse(spec.text); item.rows=item.lines.map(l=>{ const e=el('span','line',body); fill(e,l); return e; });
    if(spec.options){ item.chips=el('div','chips',note);
      spec.options.forEach((name,i)=>{ const b=el('button','chip'+(i?'':' main'),item.chips); b.textContent=name;
        b.onclick=()=>{ post({type:'choice',id:item.id,choice:i,name}); Stage.remove(item.id); }; }); }
    dress(item,spec,screen);
    const boxes=item.rows.map(e=>{ const r=e.getBoundingClientRect(); return {x:r.x,y:r.y+r.height/2,w:r.width}; });
    const long=boxes.reduce((s,b)=>s+b.w,0)||1, ms=clamp(long*.75,140,620), n=boxes.length;
    note.style.opacity='0';
    const showAll=()=>item.rows.forEach(e=>{ e.classList.add('shown'); e.style.clipPath=''; });
    spark({x:boxes[0].x,y:boxes[0].y},t=>{ let left=long*t,i=0; while(i<n-1&&left>boxes[i].w){ left-=boxes[i].w; item.rows[i].classList.add('shown'); item.rows[i].style.clipPath=''; i++; }
      const f=clamp(left/(boxes[i].w||1),0,1); item.rows[i].style.clipPath=`inset(-20% ${(1-f)*100-4*f}% -20% -4%)`; return {x:boxes[i].x+boxes[i].w*f,y:boxes[i].y}; },
      ms,()=>{ note.style.transition='opacity .1s linear, left .3s var(--out), top .3s var(--out)'; note.style.opacity='1'; });
    const end=setTimeout(()=>{ note.style.opacity='1'; showAll(); report(); },ms+320); item.stop=()=>clearTimeout(end);
    item.update=(next,where)=>{ clearTimeout(end); note.style.opacity='1'; const lines=parse(next.text), body=note.firstChild;
      note.classList.remove('small','normal','big','huge'); note.classList.add(next.size||'normal');
      lines.forEach((l,i)=>{ if(!item.rows[i]) item.rows[i]=el('span','line',body); fill(item.rows[i],l,item.lines[i]||{}); });
      while(item.rows.length>lines.length) item.rows.pop().remove();
      showAll(); item.lines=lines; item.spec=next; dress(item,next,where); }; }
  makers.note=write; makers.choices=write;

  // Keep the entire checked answer accessible even on a small monitor.
  makers.result=(item,spec,screen)=>{
    const note=item.note=el('div','note bubble result',item.el);
    const body=el('div','result-body',note);
    // Lines with wide gaps inside are columns, which only fit in equal letters.
    const isTable=String(spec.text).split('\n').filter(l=>/\S {2,}\S/.test(l)).length>2;
    note.classList.toggle('columns',isTable);
    note.style.maxWidth=(isTable?screen.w*.8:Math.min(520,screen.w*.65))+'px';
    const line=22, height=Math.max(1,Math.floor((screen.h*.82-72)/line))*line;
    body.style.maxHeight=height+'px';
    const content=el('div','',body);
    content.textContent=spec.text;
    const pages=Math.ceil(body.scrollHeight/height);
    if(pages>1){
      // Fixed page height keeps the final page aligned with a whole line.
      content.style.height=pages*height+'px';
      const nav=el('div','result-nav',note);
      const back=icon(el('button','chip',nav),'arrow_back');
      const counter=el('span','',nav);
      const next=icon(el('button','chip',nav),'arrow_forward');
      let page=0;
      const go=at=>{
        page=clamp(at,0,pages-1);
        body.scrollTop=page*height;
        counter.textContent=(page+1)+' / '+pages;
        back.disabled=page===0; next.disabled=page===pages-1;
      };
      back.onclick=()=>go(page-1); next.onclick=()=>go(page+1); go(0);
    }
    dress(item,spec,screen);
  };

  // Pictures side by side: as large as fits, all of one height in a row.
  makers.pictures=(item,spec,screen)=>{
    const note=item.note=el('div','note bubble pictures',item.el), all=spec.pictures, gap=12;
    const widest=screen.w*.84, highest=screen.h*.74;
    const rowsOf=count=>{ const each=Math.ceil(all.length/count), rows=[];
      for(let i=0;i<all.length;i+=each) rows.push(all.slice(i,i+each)); return rows; };
    const heightFor=rows=>Math.min(...rows.map(row=>(widest-gap*(row.length-1))/row.reduce((sum,p)=>sum+p.w/p.h,0)),
      (highest-(gap+22)*rows.length)/rows.length, Math.max(...all.map(p=>p.h))*2/devicePixelRatio);
    let best=null;
    for(let count=1;count<=all.length;count++){ const rows=rowsOf(count), h=heightFor(rows); if(!best||h>best.h) best={rows,h}; }
    for(const row of best.rows){ const line=el('div','picture-row',note);
      for(const p of row){ const box=el('figure','',line), img=el('img','',box);
        img.src=p.src; img.style.height=best.h+'px'; img.style.width=best.h*p.w/p.h+'px';
        if(p.caption){ const words=el('figcaption','',box); words.textContent=p.caption; words.style.maxWidth=img.style.width; } } }
    dress(item,{...spec,look:'bubble',at:{x:screen.x+screen.w/2,y:screen.y+screen.h/2}},screen);
  };

  const clock=s=>{ const n=Math.max(0,Math.ceil(s)), h=Math.floor(n/3600), m=Math.floor(n/60)%60, two=v=>String(v).padStart(2,'0');
    return h?`${h}:${two(m)}:${two(n%60)}`:`${m}:${two(n%60)}`; };
  makers.timer=(item,spec,screen)=>{ const until=performance.now()+spec.seconds*1000, label=spec.text?spec.text+'\n':'';
    write(item,{...spec,size:spec.size||'big',text:label+clock(spec.seconds)},screen); const stop=item.stop; let done=false;
    let leaves=0; const beat=setInterval(()=>{ const left=(until-performance.now())/1000, row=item.rows[item.rows.length-1]; row.textContent=clock(left);
      if(left<=0&&!done){ done=true; clearInterval(beat); item.note.classList.add('ringing'); post({type:'timer',id:item.id}); leaves=setTimeout(()=>Stage.remove(item.id),6000); } },200);
    item.update=null; item.stop=()=>{ stop(); clearInterval(beat); clearTimeout(leaves); }; };
})();
