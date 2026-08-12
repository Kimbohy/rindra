// Local walkthrough only. Events, levels and devices are examples.
const $=id=>document.getElementById(id)
const pages=['output','keyboard','instrument','play']
const outputs=['Built-in audio','USB interface']
const boards=['Stage 88','Upper 61']
const plugins=[
 {name:'Practice Piano',type:'Native',presets:['Felt upright','Bright grand','Warm grand']},
 {name:'Pianoteq',type:'Windows',presets:['Concert grand','Soft piano']},
 {name:'Kontakt',type:'Windows',presets:['Studio strings','Chamber strings']}
]
const symbols={
 laptop:'M4 4h16v12H4zM2 19h20M9 16h6',
 box:'M2 5h20v14H2zM10 12a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0M14 10h5m-5 4h3',
 keys:'M2 5h20v14H2zM7 5v8m5-8v8m5-8v8M5 13v6m5-6v6m5-6v6m5-6v6',
 sound:'M2 10v4m4-8v12M10 3v18m4-14v10m4-12v14m4-10v6'
}
const icon=key=>`<span class="badge"><svg aria-hidden="true" viewBox="0 0 24 24"><path d="${symbols[key]}"/></svg></span>`
const db=value=>(value>0?'+':'')+String(value).replace('-','−')+' dB'
const keyName=n=>['C','C♯','D','D♯','E','F','F♯','G','G♯','A','A♯','B'][n%12]+(Math.floor(n/12)-1)
const clone=o=>JSON.parse(JSON.stringify(o))
const keys=[...Array(25)].map((_,i)=>48+i)
const held=new Map(),ringing=new Map()
let page,system,profiles,usbOnline,boardOnline,muted,noSignal,bridge,selected,scanned
let rack,saved,saveNote,pedal,last,tone,toneTimer
const profile=()=>profiles[system]
const mainAvailable=()=>profile().out===0||(usbOnline&&profile().restored)
const connected=()=>boardOnline[profile().board]
const hasSound=()=>rack.plugin!==null
const loaded=()=>hasSound()&&!issue(rack.plugin)
const audioName=()=>outputs[profile().out]+' · 1–2'
const driver=()=>system?'WASAPI':'PipeWire'
const notes=()=>[...new Set([...held.values()].flatMap(event=>event.pitches).concat([...ringing.keys()]))].sort((a,b)=>a-b)
function issue(id){
 if(id===null)return 'Choose an instrument'
 if(id>0&&!system&&!bridge)return 'Windows setup needed'
 if(id===2&&!profile().libraryReady)return 'Library missing'
 return ''
}
function reset(){
 profiles=[0,1].map(()=>({out:0,restored:true,board:0,rate:0,frames:0,libraryReady:false}))
 system=0;usbOnline=true;boardOnline=[true,true];muted=false;noSignal=false
 bridge=false;selected=0;scanned=false
 rack={name:'Sunday Piano',plugin:null,preset:0,gain:-9,pad:false,padGain:-18}
 saved=null;saveNote=''
 $('velocity').value=92
 go(0)
}
function releaseAll(){
 held.clear();ringing.clear();pedal=false;last=''
}
function stopTone(){
 clearTimeout(toneTimer)
 tone='idle'
}
function go(n){
 if(n===3&&!loaded())n=2
 releaseAll();stopTone()
 page=n
 if(page===2)scanned=true
 render()
}
function startTone(){
 stopTone()
 if(!mainAvailable()||muted)return
 tone='left';signals()
 toneTimer=setTimeout(()=>{
  tone='right';signals()
  toneTimer=setTimeout(()=>{tone='done';signals()},720)
 },720)
}
function press(id,pitches){
 if(!connected()||held.has(id))return
 const velocity=+$('velocity').value
 held.set(id,{pitches,velocity})
 pitches.forEach(n=>ringing.delete(n))
 last=pitches.map(keyName).join(' ')+' · '+velocity
 signals()
}
function release(id){
 if(!held.has(id))return
 const {pitches,velocity}=held.get(id)
 held.delete(id)
 if(pedal)pitches.forEach(n=>{
  if(![...held.values()].some(event=>event.pitches.includes(n)))ringing.set(n,velocity)
 })
 signals()
}
function makeKeyboard(){
 let white=0
 for(const n of keys){
  const key=document.createElement('button')
  const name=keyName(n)
  key.dataset.pitch=n
  key.setAttribute('aria-label','Play '+name)
  if(name.includes('♯')){
   key.className='sharp'
   key.style.left=(white/15*100-2.15)+'%'
  }else{
   white++
   if(n%12===0)key.textContent=name
  }
  key.onpointerdown=e=>{
   if(e.button!==0)return
   key.setPointerCapture(e.pointerId)
   press('p'+e.pointerId,[n])
  }
  key.onpointerup=key.onpointercancel=key.onlostpointercapture=e=>release('p'+e.pointerId)
  key.onkeydown=e=>{
   if(![' ','Enter'].includes(e.key))return
   e.preventDefault();if(!e.repeat)press('k'+n,[n])
  }
  key.onkeyup=key.onblur=()=>release('k'+n)
  key.onclick=e=>{
   if(e.detail===0){press('tap',[n]);release('tap')}
  }
  $('keys').append(key)
 }
}
function notice(title,text,state='',action='',run=null){
 $('diagnostic').className=state
 $('diagnosis').textContent=title
 $('hint').textContent=text
 $('fix').hidden=!action
 $('fix').textContent=action
 $('fix').onclick=run
}
function meter(id,value,text,warning=false){
 const el=$(id)
 el.classList.toggle('active',value>0)
 el.classList.toggle('warn',warning)
 el.querySelector('span').textContent=text
 el.querySelector('i').style.width=Math.max(0,Math.min(100,value))+'%'
}
function signals(){
 const input=connected(),output=mainAvailable(),pitches=notes()
 const midi=held.size>0,playing=page===3&&pitches.length>0
 const generated=playing&&loaded()&&!noSignal
 const inputVelocity=Math.max(0,...[...held.values()].map(event=>event.velocity))
 const level=generated?Math.max(8,Math.round(Math.max(inputVelocity,...ringing.values())*0.72)):0
 const test=tone==='left'||tone==='right'
 const main=output&&!muted?(test?34:generated?Math.max(2,level+rack.gain+(rack.pad?Math.max(1,Math.round(9+rack.padGain/4)):0)):0):0
 $('tone').disabled=!output||muted||test
 $('toneMsg').textContent=!output?'The selected output is unavailable.':muted?'Main is muted.':test?'Testing the '+tone+' channel…':tone==='done'?'Test complete · Both channels shown.':'Watch the left and right meters in this silent example.'
 document.querySelectorAll('.stereo i').forEach((bar,i)=>bar.style.width=tone===['left','right'][i]?'55%':'0%')
 $('device').textContent=audioName()
 $('mute').setAttribute('aria-pressed',muted)
 $('mute').textContent=muted?'Unmute Main':'Mute Main'
 $('pedal').textContent=pedal?'Lift pedal':'Press pedal'
 $('pedal').setAttribute('aria-pressed',pedal)
 $('chord').textContent=held.has('chord')?'Release chord':'Hold chord'
 $('chord').disabled=$('pedal').disabled=!input
 $('notes').textContent=pitches.length?pitches.map(keyName).join(' · ')+(midi?' held':' sustained'):input?'Keys released':'Input missing'
 document.querySelectorAll('#keys button').forEach(b=>{
  b.disabled=!input
  const n=+b.dataset.pitch
  b.classList.toggle('held',pitches.includes(n)&&!ringing.has(n))
  b.classList.toggle('ringing',ringing.has(n))
 })
 meter('midiMeter',100*inputVelocity/127,!input?'Disconnected':midi?last:last?'Last · '+last:boards[profile().board],!input)
 meter('synthMeter',level,!hasSound()?'No sound loaded':!loaded()?issue(rack.plugin):noSignal?'Silent':generated?(midi?'Playing':'Sustained'):plugins[rack.plugin].name,hasSound()&&(!loaded()||noSignal))
 meter('mainMeter',main,!output?'Output missing':muted?'Muted':test?'Test · '+tone:main?'Signal present':'Idle',!output||muted)
 if(!output){
  if(usbOnline)notice('USB is back','Confirm the saved pair before sending audio to it.','warn','Restore USB 1–2',()=>{
   releaseAll();profile().restored=true;render()
  })
  else notice('USB output missing','Main stays silent. The laptop output remains unused.','warn','Reconnect USB',toggleUSB)
 }else if(muted){
  notice('Main is muted','Unmute Main to let the selected output receive the mix.','warn')
 }else if(page===0){
  if(test||tone==='done')notice('Main · '+audioName(),test?'The test goes straight to Main. No keyboard or instrument is needed.':'The simulated test reached both channels. Continue with the keyboard.','ok')
  else notice('Check the output','Test Main or continue to the keyboard. The test is optional.')
 }else if(!input){
  notice('Keyboard disconnected','The saved input stays selected. Reconnect it or choose another keyboard.','warn','Reconnect keyboard',toggleInput)
 }else if(page===1){
  notice(last?'Input received':'Try a key',last?'Channel 1 · '+last+' · Sustain '+(pedal?'down':'up')+'. The instrument comes next.':'Play the keys below or choose Hold chord. The MIDI meter responds before a sound is loaded.',last?'ok':'')
 }else if(page===2){
  notice(issue(selected)||'Sound available',issue(selected)?'Review the setup message for this sound. You can also choose the native practice piano.':'Load the instrument and play a chord to check the complete path.',issue(selected)?'warn':'ok')
 }else if(!loaded()){
  notice('Instrument unavailable',issue(rack.plugin),'warn','Check instrument',()=>go(2))
 }else if(noSignal){
  notice('Instrument is silent','The instrument output is disabled in this example. MIDI can still reach the rack.','warn','Restore instrument',()=>{noSignal=false;releaseAll();render()})
 }else if(generated){
  notice(midi?'Sound reaches Main':'The pedal is holding the sound',midi?(pedal?'Release the keys to test sustain.':'Press the sustain pedal, then release the keys.'):'Lift the sustain pedal to let the chord finish.','ok')
 }else{
  notice(last?'Notes released':'Try a sustained chord',last?'Play another chord or save this sound.':'Hold a chord, press the sustain pedal and release the chord. Watch each meter.')
 }
}
function options(){
 const cfg=profile()
 $('rate').selectedIndex=cfg.rate
 $('frames').selectedIndex=cfg.frames
 $('profile').textContent=$('os').value+' · '+driver()+' · '+audioName()
 $('usb').textContent=usbOnline?'Disconnect USB':'Reconnect USB'
 $('inputName').textContent=boards[cfg.board]
 $('unplug').textContent=connected()?'Disconnect keyboard':'Reconnect keyboard'
 $('pluginFault').textContent=noSignal?'Restore instrument':'Silence instrument'
 $('driver').textContent=driver()+' · '+(cfg.rate?$('rate').value:'48 kHz auto')+' · '+(cfg.frames?$('frames').value+' frames':'128 frames auto')+' · Example settings'
}
function toggleUSB(){
 usbOnline=!usbOnline
 if(!usbOnline)profiles.forEach(c=>{if(c.out===1)c.restored=false})
 if(profile().out===1){releaseAll();stopTone()}
 render()
}
function toggleInput(){
 const i=profile().board
 boardOnline[i]=!boardOnline[i]
 releaseAll();render()
}
function renderCards(){
 const cfg=profile()
 outputs.forEach((name,i)=>{
  const b=$('dest'+i)
  b.setAttribute('aria-pressed',cfg.out===i)
  b.disabled=i===1&&!usbOnline
  b.querySelector('small').textContent=b.disabled?'Disconnected':cfg.out===i&&!mainAvailable()?'Restore required':i?'Outputs 1–2':'Laptop · Stereo'
 })
 boards.forEach((name,i)=>{
  const b=$('board'+i)
  b.setAttribute('aria-pressed',cfg.board===i)
  b.disabled=!boardOnline[i]
  b.querySelector('small').textContent=b.disabled?'Disconnected':'MIDI · Channel 1'
 })
 $('found').textContent=scanned?'Example scan · 3 VST3 instruments. Setup status is simulated.':''
 plugins.forEach((plugin,i)=>{
  const b=$('plugin'+i),fault=issue(i)
  b.setAttribute('aria-pressed',selected===i)
  b.querySelector('small').textContent=(i===0?'Native test VST3':system?'Windows VST3 · Native':'Windows VST3 · Bridge')
  const status=b.querySelector('.status')
  status.classList.toggle('ok',!fault)
  status.textContent=fault||(rack.plugin===i?'Loaded':'Ready')
 })
 const needsBridge=selected>0&&!system&&!bridge
 $('pluginTitle').textContent=needsBridge?'Windows VST3 on Debian':plugins[selected].presets[selected===rack.plugin?rack.preset:0]
 $('pluginMsg').textContent=needsBridge?'Check format, activation and bridge compatibility on Debian. The example assumes a Windows VST3.':
  issue(selected)?'Kontakt needs the sample library for this patch. Locate it on this computer and recheck.':
  selected===0?'A fictional native test piano for this walkthrough.':'An example of a prepared sound. Test the real plugin on your machine.'
 $('resolve').hidden=!issue(selected)
 $('resolve').textContent=needsBridge?'Simulate bridge ready':'Simulate library found'
}
function describeSave(){
 $('save').disabled=!hasSound()||!rack.name.trim()
 $('reopen').disabled=!saved
 $('saveInfo').textContent=saveNote||(saved?'Saved in this tab · '+saved.name+'.rindra':'A saved example lasts until this page reloads.')
}
function render(){
 $('os').selectedIndex=system
 $('system').textContent=driver()
 document.querySelectorAll('nav button').forEach((b,i)=>{
  b.disabled=i===3&&(page===2?!!issue(selected):!loaded())
  if(i===page)b.setAttribute('aria-current','step')
  else b.removeAttribute('aria-current')
 })
 pages.forEach((id,i)=>$(id).hidden=i!==page)
 $('piano').hidden=page!==1&&page!==3
 $('steps').hidden=page===3
 $('saveRow').hidden=page!==3
 $('back').hidden=page===0
 $('next').textContent=['Choose keyboard →','Choose instrument →','Load & play →',''][page]
 $('next').disabled=page===2&&!!issue(selected)
 options();renderCards()
 if(hasSound()){
  $('sound').textContent=plugins[rack.plugin].name
  $('preset').replaceChildren(...plugins[rack.plugin].presets.map(name=>new Option(name)))
  $('preset').selectedIndex=rack.preset
 }
 $('filename').value=rack.name
 $('second').textContent=rack.pad?'Remove pad':'+ Warm Pad'
 $('second').setAttribute('aria-pressed',rack.pad)
 $('padRow').hidden=!rack.pad
 for(const key of ['gain','padGain','velocity']){
  if(key!=='velocity')$(key).value=rack[key]
  document.querySelector('output[for="'+key+'"]').textContent=key==='velocity'?$(key).value:db(rack[key])
 }
 describeSave();signals()
}

function loadSelected(){
 if(issue(selected))return
 if(selected!==rack.plugin){
  rack.plugin=selected;rack.preset=0;saveNote=''
 }
 go(3)
}
function card(id,graphic,title,plugin=false){
 return `<button id="${id}" class="${plugin?'soundRow':'card'}">${icon(graphic)}
  <span><strong>${title}</strong><small></small></span>${plugin?'<span class="status"></span>':''}</button>`
}
$('signals').innerHTML=[['midiMeter','MIDI input','blue'],['synthMeter','Instrument','lilac'],['mainMeter','Main output','mint']].map(([id,name,color])=>
 `<div class="signal" id="${id}" style="--color:var(--${color})"><div class="between"><b>${name}</b><span></span></div><div class="meter"><i></i></div></div>`).join('')
$('destinations').innerHTML=outputs.map((name,i)=>card('dest'+i,i?'box':'laptop',name)).join('')
$('keyboards').innerHTML=boards.map((name,i)=>card('board'+i,'keys',name)).join('')
$('catalog').innerHTML=plugins.map((p,i)=>card('plugin'+i,'sound',p.name,true)).join('')
makeKeyboard()
outputs.forEach((_,i)=>$('dest'+i).onclick=()=>{
 if(profile().out===i)return
 stopTone();profile().out=i;profile().restored=true;render()
})
boards.forEach((_,i)=>$('board'+i).onclick=()=>{
 if(profile().board===i)return
 releaseAll();profile().board=i;render()
})
plugins.forEach((_,i)=>$('plugin'+i).onclick=()=>{selected=i;render()})
document.querySelectorAll('nav button').forEach((b,i)=>b.onclick=()=>{
 if(i===page)return
 if(i===3&&page===2)loadSelected()
 else go(i)
})
$('next').onclick=()=>page===2?loadSelected():go(page+1)
$('back').onclick=()=>go(page-1)
$('change').onclick=()=>{selected=rack.plugin;go(2)}
$('tone').onclick=startTone
$('os').onchange=e=>{
 system=e.target.selectedIndex
 releaseAll();stopTone()
 if(hasSound()&&page===3&&!loaded()){selected=rack.plugin;go(2)}
 else render()
}
$('mute').onclick=()=>{muted=!muted;stopTone();signals()}
$('usb').onclick=toggleUSB
$('unplug').onclick=toggleInput
$('pluginFault').onclick=()=>{noSignal=!noSignal;releaseAll();render()}
$('advanced').onclick=()=>{options();$('setup').showModal()}
$('done').onclick=()=>$('setup').close()
for(const id of ['rate','frames'])$(id).onchange=e=>{
 profile()[id]=e.target.selectedIndex
 releaseAll();stopTone();render()
}
$('scan').onclick=()=>{
 scanned=true;renderCards()
 $('found').textContent='Rescan complete · '+plugins.filter((_,i)=>!issue(i)).length+' of 3 example sounds ready.'
}
$('resolve').onclick=()=>{
 if(!system&&!bridge)bridge=true
 else if(selected===2)profile().libraryReady=true
 render()
}
$('chord').onclick=()=>held.has('chord')?release('chord'):press('chord',[60,64,67])
$('pedal').onclick=()=>{pedal=!pedal;if(!pedal)ringing.clear();signals()}
$('panic').onclick=()=>{releaseAll();signals()}
window.addEventListener('blur',()=>{releaseAll();signals()})
$('preset').onchange=e=>{releaseAll();rack.preset=e.target.selectedIndex;saveNote='';render()}
$('second').onclick=()=>{releaseAll();rack.pad=!rack.pad;saveNote='';render()}
for(const id of ['gain','padGain','velocity'])$(id).oninput=e=>{
 if(id!=='velocity'){rack[id]=+e.target.value;saveNote='';describeSave()}
 document.querySelector('output[for="'+id+'"]').textContent=id==='velocity'?e.target.value:db(rack[id])
 signals()
}
$('filename').oninput=e=>{rack.name=e.target.value;saveNote='';describeSave()}
$('save').onclick=()=>{
 if(!rack.name.trim())return
 rack.name=rack.name.trim()
 saved=clone(rack)
 saveNote='Saved '+saved.name+'.rindra in this tab. Change a setting, then reopen to compare.'
 render()
}
$('reopen').onclick=()=>{
 if(!saved)return
 rack=clone(saved);selected=rack.plugin
 saveNote='Reopened '+rack.name+'.rindra · '+plugins[selected].presets[rack.preset]+'. Play a fresh note.'
 go(3)
}
$('reset').onclick=reset
reset()
