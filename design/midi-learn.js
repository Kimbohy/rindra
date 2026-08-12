// Step 16. Silent, in-memory examples of absolute controls on MIDI channel 1.
const $=id=>document.getElementById(id)
const instruments=['Concert Grand','Studio Strings']
const colors=['var(--mint)','var(--lilac)']
const sources=[
 {name:'Stage 88 · Fader 1',key:'Stage 88 · CC 21',cc:21},
 {name:'Stage 88 · Fader 2',key:'Stage 88 · CC 22',cc:22},
 {name:'Upper 61 · Fader 1',key:'Upper 61 · CC 21',cc:21}
]
const scenes=['Verse','Chorus']
const helpers={
 pickup:'Wait until the physical control reaches the recalled level. Colored marks show where to meet each fader.',
 scale:'The first movement adjusts the recalled level. Each direction uses the remaining fader travel.',
 jump:'The first movement sets the mix to the physical position. A small move can cause a large change.'
}
const limit=(x,low,high)=>Math.max(low,Math.min(high,x))
const db=g=>Number(g.toFixed(1)).toString().replace('-','−')+' dB'
const sourceLabel=s=>sources[s].key+' · Ch 1'
let scene,values,positions,show,overrides,tracking,draft,mode
const mapping=t=>overrides[scene][t]===undefined?show[t]:overrides[scene][t]
const gain=t=>values[scene][t]
const outside=(g,m)=>g<Math.min(m.from,m.to)||g>Math.max(m.from,m.to)
const physical=(g,m)=>Math.round(127*(g-m.from)/(m.to-m.from))
const mapped=(m,v)=>m.from+(m.to-m.from)*v/127

// Each target starts from its own recalled level, even when the control is shared.
function arm(t){
 const m=mapping(t)
 if(!m){tracking[t]=null;return}
 const pos=positions[m.source],level=gain(t)
 const blocked=outside(level,m)
 const goal=physical(level,m)
 tracking[t]={pos,level,goal,blocked,waiting:!blocked&&mode==='pickup'&&goal!==pos}
}
function rearm(){
 instruments.forEach((_,t)=>arm(t))
}
function scaled(a,m,v){
 if(v===a.pos)return a.level
 if(v<a.pos)return a.level+(m.from-a.level)*(a.pos-v)/a.pos
 return a.level+(m.to-a.level)*(v-a.pos)/(127-a.pos)
}
function move(s,v){
 const previous=positions[s]
 positions[s]=v
 if(draft){
  draft.source=s
  if(v!==previous)draft.moved.add(s)
  refresh()
  return
 }
 if(v===previous)return
 instruments.forEach((_,t)=>{
  const m=mapping(t)
  if(!m||m.source!==s)return
  const a=tracking[t]
  if(a.blocked)return
  if(a.waiting){
   if((previous-a.goal)*(v-a.goal)>0)return
   // A coarse jump over the marker catches the fader without moving it on this event.
   a.waiting=false;a.pos=v;a.level=gain(t)
   return
  }
  values[scene][t]=mode==='jump'?mapped(m,v):scaled(a,m,v)
  if(v===0||v===127){a.pos=v;a.level=values[scene][t]}
 })
 refresh()
}
function reset(){
 scene=0;mode='pickup';draft=null
 values=[[-4,-14],[-18,-6]]
 positions=[106,50,80]
 show=[{source:0,from:-24,to:0},null]
 // undefined inherits the show. null explicitly disables the mapping in this scene.
 overrides=[[],[]];tracking=[]
 rearm();refresh()
}
function visit(n){
 if(n===scene)return
 scene=n;draft=null;rearm();refresh()
}
function learn(t){
 const original=mapping(t)
 draft={target:t,source:null,moved:new Set()}
 $('scope').value=overrides[scene][t]===undefined?'project':'scene'
 $('from').value=original?.from??-24
 $('to').value=original?.to??0
 refresh()
 $('send0').focus({preventScroll:true})
 if(innerWidth<=860)$('status').scrollIntoView({block:'start'})
}
function endLearn(changed=[]){
 const {target,moved}=draft
 draft=null
 instruments.forEach((_,t)=>{
  if(changed.includes(t)||moved.has(mapping(t)?.source))arm(t)
 })
 refresh()
 $('learn'+target).focus({preventScroll:true})
 if(innerWidth<=860)$('status').scrollIntoView({block:'start'})
}
function plan(){
 const {target:t,source:s}=draft
 const local=$('scope').value==='scene'
 const bank=local?overrides[scene]:show
 const effective=k=>local?mapping(k):show[k]
 const current=effective(t),other=1-t
 const from=$('from').valueAsNumber,to=$('to').valueAsNumber
 const conflict=s!==null&&effective(other)?.source===s
 const same=current&&current.source===s&&current.from===from&&current.to===to
 const valid=[from,to].every(x=>Number.isInteger(x)&&x>=-24&&x<=0)&&from!==to
 return {t,s,local,bank,current,other,from,to,conflict,same,valid}
}
function apply(action){
 const {t,s,local,bank,other,from,to,conflict,same,valid}=plan()
 const changed=[t]
 if(action==='inherit')delete overrides[scene][t]
 else if(action==='clear')bank[t]=null
 else{
  if(s===null||!valid||same&&action!=='replace')return
  if(action==='replace'&&conflict){bank[other]=null;changed.push(other)}
  bank[t]={source:s,from,to}
 }
 // Whole-show edits do not disturb an active per-scene override.
 endLearn(changed.filter(k=>local||action==='inherit'||overrides[scene][k]===undefined))
}
function review(){
 const {t,s,local,current,other,from,to,conflict,same,valid}=plan()
 const otherName=instruments[other]
 $('editing').textContent='Learn · '+instruments[t]
 $('captured').textContent=s===null?'Waiting for a fader…':sourceLabel(s)+' · Value '+positions[s]
 $('existing').textContent=s===null?'Move a simulated fader or choose Send.':
  conflict?'Also assigned to '+otherName+'.':current?.source===s?'Already assigned to this instrument.':'Available for this instrument.'
 const parts=[]
 if(current)parts.push('Currently linked to '+sources[current.source].key+'.')
 if(!valid)parts.push('Set two different whole numbers between −24 and 0 dB.')
 else{
  parts.push(`Moving up will ${from<to?'raise':'lower'} the level from ${db(from)} to ${db(to)}.`)
  if(outside(gain(t),{from,to}))parts.push('The current level is outside this range. Control will wait until the level is in range.')
 }
 if(!local&&overrides[scene].some(a=>a!==undefined))parts.push('Scene overrides keep priority.')
 if(conflict)parts.push('Replace unlinks '+otherName+' from this control.')
 $('review').textContent=parts.join(' ')
 $('assign').textContent=same?'Already mapped':conflict?'Add target':current?'Update mapping':'Assign'
 $('assign').disabled=!valid||s===null||!!same
 $('replace').hidden=!conflict
 $('replace').disabled=!valid
 $('clear').hidden=!current
 $('inherit').hidden=overrides[scene][t]===undefined
 $('clear').textContent=local?'Unmap in this scene':'Remove show mapping'
}
function status(heading,help,action='',run=null,state=''){
 $('status').dataset.state=state
 $('message').textContent=heading
 $('hint').textContent=help
 $('action').hidden=!action
 $('action').textContent=action
 $('action').onclick=run
 $('action').disabled=!action
}
function guide(){
 if(draft){
  const {target:t,source:s}=draft
  if(s===null)status('Move the control for '+instruments[t],'Learning leaves both Main levels unchanged.','Cancel Learn',()=>endLearn(),'learn')
  else status(sourceLabel(s)+' detected','Review the range and assignment. Move another control to change the selection.','Review',()=>$('assignment').scrollIntoView({block:'center'}),'learn')
  return
 }
 const blocked=tracking.findIndex(a=>a?.blocked)
 const waiting=tracking.findIndex(a=>a?.waiting)
 const offset=tracking.findIndex(a=>a&&a.pos!==a.goal&&Math.abs(a.pos-a.goal)<127)
 const next=1-scene
 if(blocked>=0){
  status(instruments[blocked]+' is outside its assigned range','Widen the mapping or move the on-screen fader into its range.','Edit mapping',()=>learn(blocked),'wait')
 }else if(waiting>=0){
  const {source}=mapping(waiting),{goal}=tracking[waiting]
  status(`${instruments[waiting]} stays at ${db(gain(waiting))}`,`Move ${sources[source].name} from ${positions[source]} to ${goal}. The next move will control the mix.`,'Match '+goal,()=>move(source,goal),'wait')
 }else if(!instruments.some((_,t)=>mapping(t))){
  status('No faders assigned','Select Learn beside an instrument and move a physical control.')
 }else if(mode==='scale'&&offset>=0){
  const m=mapping(offset),a=tracking[offset],v=positions[m.source]
  const heading=scenes[scene]+' · '+instruments[offset]
  if(v===a.pos){
   const step=v===127||(v>0&&a.level!==m.from)?v-1:v+1
   const hint=sources[m.source].name+' is at '+v+'. Try moving one step to '+step+'.'
   status(heading+' starts at '+db(a.level),hint,'Move to '+step,()=>move(m.source,step))
  }else{
   status(heading+' · '+db(a.level)+' → '+db(gain(offset)),sources[m.source].name+' moved from '+a.pos+' to '+v+'.','Try '+scenes[next],()=>visit(next))
  }
 }else{
  status(scenes[scene]+' · Main mix',mode==='jump'?'Jump is selected. Watch for a level change on the next move.':'Change scenes to compare recalled levels with the physical controls.','Try '+scenes[next],()=>visit(next))
 }
}
function rail(input,value){
 input.value=value
 input.style.setProperty('--value',100*(value-input.min)/(input.max-input.min)+'%')
}
function refresh(){
 $('verse').setAttribute('aria-pressed',scene===0)
 $('chorus').setAttribute('aria-pressed',scene===1)
 $('scene').textContent=scenes[scene]
 $('levels').hidden=!!draft
 $('assignment').hidden=!draft
 $('mode').value=mode
 $('mode').disabled=!!draft
 $('modeHelp').textContent=helpers[mode]
 sources.forEach((source,s)=>{
  rail($('source'+s),positions[s])
  $('reading'+s).value=positions[s]
  $('send'+s).hidden=!draft
  const ids=[0,1].filter(t=>mapping(t)?.source===s)
  $('desc'+s).textContent='CC '+source.cc+' · '+(ids.length?ids.map(t=>instruments[t]).join(' + '):'Unassigned')
  $('marks'+s).innerHTML=ids.filter(t=>tracking[t]?.waiting).map(t=>`<i style="--color:${colors[t]};left:${tracking[t].goal*100/127}%"></i>`).join('')
 })
 instruments.forEach((_,t)=>{
  const m=mapping(t),a=tracking[t]
  rail($('level'+t),gain(t))
  $('level'+t).setAttribute('aria-valuetext',db(gain(t)))
  $('value'+t).value=db(gain(t))
  const label=$('state'+t)
  label.replaceChildren()
  if(!m){label.textContent='No controller assigned';return}
  const scope=overrides[scene][t]===undefined?'Show':scenes[scene]
  label.append(`${sources[m.source].key} · ${scope} · ${m.from<m.to?'↑':'↓'}`)
  const badge=document.createElement('span')
  badge.className=a.waiting||a.blocked?'wait':'ready'
  badge.textContent=a.blocked?'Outside range':a.waiting?'Waiting':'Linked'
  label.append(badge)
  if(a.waiting){
   const match=document.createElement('button')
   match.textContent='Match '+a.goal
   match.setAttribute('aria-label','Match '+instruments[t]+' at '+a.goal)
   match.onclick=()=>move(m.source,a.goal)
   label.append(match)
  }
 })
 if(draft)review()
 guide()
}
$('inputs').innerHTML=sources.map((source,s)=>`
 <div class="source">
  <div class="between"><h3>${source.name}</h3><div class="row">
   <button id="send${s}" aria-label="Send ${source.key}">Send</button>
   <output for="source${s}" id="reading${s}"></output>
  </div></div>
  <div class="rail"><span>0</span><div class="track">
   <input type="range" id="source${s}" min="0" max="127" aria-label="${source.name}">
   <div class="markers" id="marks${s}"></div>
  </div><span>127</span></div>
  <div class="desc" id="desc${s}"></div>
 </div>`).join('')
$('targets').innerHTML=instruments.map((name,t)=>`
 <div class="target" style="--rail:${colors[t]}">
  <div class="between"><h3>${name}</h3><div class="row">
   <output id="value${t}" for="level${t}"></output>
   <button id="learn${t}" aria-label="Learn ${name}">Learn</button>
  </div></div>
  <div class="rail"><span>−24</span><input type="range" id="level${t}" min="-24" max="0" step="0.1" aria-label="${name} Main level"><span>0 dB</span></div>
  <div class="state" id="state${t}"></div>
 </div>`).join('')
sources.forEach((_,s)=>{
 $('source'+s).oninput=e=>move(s,+e.target.value)
 $('send'+s).onclick=()=>move(s,positions[s])
})
instruments.forEach((_,t)=>{
 $('level'+t).oninput=e=>{values[scene][t]=+e.target.value;arm(t);refresh()}
 $('learn'+t).onclick=()=>learn(t)
})
$('reset').onclick=reset
$('verse').onclick=()=>visit(0)
$('chorus').onclick=()=>visit(1)
$('mode').onchange=e=>{mode=e.target.value;rearm();refresh()}
$('cancel').onclick=()=>endLearn()
document.onkeydown=e=>{if(e.key==='Escape'&&draft)endLearn()}
$('reverse').onclick=()=>{
 const v=$('from').value
 $('from').value=$('to').value;$('to').value=v
 review()
}
for(const id of ['scope','from','to'])$(id).oninput=review
for(const id of ['assign','replace','clear','inherit'])$(id).onclick=()=>apply(id)
reset()
if(['#scale','#pickup','#jump'].includes(location.hash)){
 mode=location.hash.slice(1)
 visit(1)
}
if(location.hash==='#learn')learn(1)
