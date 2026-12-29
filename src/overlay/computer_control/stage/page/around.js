// Around the orb: the name of the job, its controls, and what is being said.
(()=>{
  const {root,el,icon,orb,post,clamp,report}=Stage;
  const job=el('div','',root); job.id='job';
  const info=el('div','info',job), command=el('div','command',info);
  const mode=el('span','mode',command), phase=el('span','phase',command);
  const name=el('div','name',info), detail=el('div','detail',info);
  const button=(symbol,type,cls)=>{ const b=icon(el('button',cls,job),symbol); b.onclick=()=>post({type}); return b; };
  button('keyboard','askTyping','extra keyboard');
  const voice=button('volume_up','voice','extra sound'), ear=button('mic','ear','extra sound');
  const stop=button('stop','stop','stop'), end=button('close','endSession','end-session');
  const speech=el('div','',root); speech.id='speech'; const words=el('div','',speech);
  let title='', watch='', rest='', near=false, gone=null, current=null;

  function layout(){
    const o=orb(); if(!o.live){ job.classList.remove('on'); speech.classList.remove('on'); report(); return; }
    job.classList.toggle('on',!!(current||title||watch||(near&&rest)));
    const {x:left,y:top,w,h}=o.room, end=left+w, bottom=top+h, right=o.x>left+w/2;
    job.style.maxWidth=Math.min(current?320:280,w-16)+'px';
    const half=job.offsetWidth/2, center=clamp(o.x,left+half+8,end-half-8), height=job.offsetHeight;
    // Keep the status on one side as its height changes. The animated orb
    // floats around its anchor, with the largest relative drift on small screens.
    const clearance=current?Math.max(o.r*1.55,o.r+32):o.r*1.55;
    let below=o.y+clearance, above=o.y-clearance-height;
    const input=document.getElementById('cmd');
    if(current&&input.offsetHeight){
      const box=input.getBoundingClientRect();
      if(box.top>o.y) below=Math.max(below,box.bottom+8);
      else above=Math.min(above,box.top-height-8);
    }
    job.style.left=center+'px';
    const useTop=current?o.y>top+h/2:below+height+8>bottom;
    job.style.top=clamp(useTop?above:below,top+8,bottom-height-8)+'px';
    const gap=current?Math.max(o.r*1.7,half+12+(right?o.x-center:center-o.x)):o.r*1.7;
    speech.style.maxWidth=Math.min(420,w*.4,(right?o.x-left:end-o.x)-gap-8)+'px';
    speech.style.top=clamp(o.y-speech.offsetHeight/2,top+8,bottom-speech.offsetHeight-8)+'px';
    if(right){ speech.style.left='auto'; speech.style.right=innerWidth-o.x+gap+'px'; } else { speech.style.right='auto'; speech.style.left=o.x+gap+'px'; }
    report(); }
  function refresh(){
    name.textContent=title||watch||(!current&&near?rest:'');
    name.classList.toggle('working',!!title);
    job.classList.toggle('open',near); layout(); setTimeout(report,260); }

  /// Words appear one by one; those already shown stay still while the text grows.
  function say(text,heard){ clearTimeout(gone); const list=text.split(/\s+/).filter(Boolean);
    speech.classList.toggle('heard',!!heard);
    if(words.children[0]&&words.children[0].textContent!==list[0]) words.textContent='';
    list.forEach((w,i)=>{ const have=words.children[i]; if(have){ if(have.textContent!==w) have.textContent=w; } else el('span','w',words).textContent=w; });
    while(words.children.length>list.length) words.lastChild.remove();
    speech.classList.toggle('on',list.length>0); layout(); }
  const hush=after=>{ clearTimeout(gone); gone=setTimeout(()=>{ speech.classList.remove('on'); report(); gone=setTimeout(()=>words.textContent='',220); },after); };

  Object.assign(Stage,{ say, hush, layout,
    labels(stopTask,endSession){
      for(const [control,label] of [[stop,stopTask],[end,endSession]]){
        control.title=label; control.setAttribute('aria-label',label);
      }
    },
    command(next){
      current=next;
      job.classList.toggle('text-only',!!next);
      command.dataset.state=next?.state||'';
      mode.textContent=next?.mode||'';
      phase.textContent=next?.id?'#'+next.id+' '+next.label:'';
      detail.textContent=next?(next.id?next.detail:next.label):'';
      refresh();
    },
    job(text){ title=text||''; refresh(); },
    watching(text){ watch=text||''; refresh(); },
    resting(text){ rest=text; refresh(); },
    near(on){ if(on!==near){ near=on; refresh(); } },
    switches(voiceOn,earOn){ icon(voice,voiceOn?'volume_up':'volume_off'); ear.classList.toggle('off',!earOn); } });
  // The orb's own script runs after this one and calls back whenever the orb moved.
  addEventListener('load',()=>{ window.cc.onmove=layout; layout(); });
  addEventListener('resize',()=>setTimeout(layout));
})();
