// Around the orb: the name of the job, its controls, and what is being said.
(()=>{
  const {root,el,icon,orb,post,clamp,report}=Stage;
  const job=el('div','',root); job.id='job';
  const name=el('span','name',job), button=(symbol,type,cls)=>{ const b=icon(el('button',cls,job),symbol); b.onclick=()=>post({type}); return b; };
  button('keyboard','askTyping','extra'); const voice=button('volume_up','voice','extra'), ear=button('mic','ear','extra'); button('stop','stop','stop');
  const speech=el('div','',root); speech.id='speech'; const words=el('div','',speech);
  let title='', watch='', rest='', near=false, gone=null;

  function layout(){
    const o=orb(); if(!o.live){ job.classList.remove('on'); speech.classList.remove('on'); report(); return; }
    const {x:left,y:top,w,h}=o.room, end=left+w, bottom=top+h, right=o.x>left+w/2, half=job.offsetWidth/2;
    job.style.left=clamp(o.x,left+half+8,end-half-8)+'px'; job.style.top=(o.y+o.r*1.55+36>bottom?o.y-o.r*1.55-28:o.y+o.r*1.55)+'px';
    speech.style.maxWidth=Math.min(420,w*.4,(right?o.x-left:end-o.x)-o.r*1.7-8)+'px';
    speech.style.top=clamp(o.y-speech.offsetHeight/2,top+8,bottom-speech.offsetHeight-8)+'px';
    if(right){ speech.style.left='auto'; speech.style.right=innerWidth-o.x+o.r*1.7+'px'; } else { speech.style.right='auto'; speech.style.left=o.x+o.r*1.7+'px'; }
    report(); }
  function refresh(){ const text=title||watch||(near?rest:''); if(text) name.textContent=text; name.classList.toggle('working',!!title);
    job.classList.toggle('on',!!text); job.classList.toggle('open',near); layout(); setTimeout(report,260); }

  /// Words appear one by one; those already shown stay still while the text grows.
  function say(text,heard){ clearTimeout(gone); const list=text.split(/\s+/).filter(Boolean);
    speech.classList.toggle('heard',!!heard);
    if(words.children[0]&&words.children[0].textContent!==list[0]) words.textContent='';
    list.forEach((w,i)=>{ const have=words.children[i]; if(have){ if(have.textContent!==w) have.textContent=w; } else el('span','w',words).textContent=w; });
    while(words.children.length>list.length) words.lastChild.remove();
    speech.classList.toggle('on',list.length>0); layout(); }
  const hush=after=>{ clearTimeout(gone); gone=setTimeout(()=>{ speech.classList.remove('on'); report(); gone=setTimeout(()=>words.textContent='',220); },after); };

  Object.assign(Stage,{ say, hush, layout,
    job(text){ title=text||''; refresh(); },
    watching(text){ watch=text||''; refresh(); },
    resting(text){ rest=text; },
    near(on){ if(on!==near){ near=on; refresh(); } },
    switches(voiceOn,earOn){ icon(voice,voiceOn?'volume_up':'volume_off'); ear.classList.toggle('off',!earOn); } });
  // The orb's own script runs after this one and calls back whenever the orb moved.
  addEventListener('load',()=>{ window.cc.onmove=layout; layout(); });
  addEventListener('resize',()=>setTimeout(layout));
})();
