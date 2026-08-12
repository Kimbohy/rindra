// Step 18. A silent study of one physical key, with no audio or device access.
const $=id=>document.getElementById(id)
const stringsCurve={min:80,max:127,full:110,gradual:true,curve:0}
const parts={
 input:['Keyboard · Device adapter','The input adapter timestamps notes and pedal changes. Lifting a key sends its release immediately, even with the pedal down. The instruments handle the sustain.','Try the two keyboards','midi-engine.html'],
 route:['Routing · Shared Rust core','The router checks the original velocity for each layer and remembers which instruments started the note. Releases follow that record, even after a transpose or scene change.','Try a scene change','scene-change.html'],
 piano:['Piano · Instrument worker','The piano receives the original velocity. Its worker owns the instrument, sound settings and editor. Its audio goes to the mixer once per interval.','Try setup and recall','first-sound.html'],
 strings:['Strings · Second worker','The strings enter at 80 and reach the played velocity at 110. At 90 they receive 37. A separate worker lets us test whether the piano continues if the strings stop.','Adjust the response curve','rindra.html#velocity'],
 main:['Main · Audio mixer','The mixer applies each instrument’s level and combines available signals. A missing part should stay silent without delaying or repeating the healthy instrument.','Explore output routing','audio-routing.html']
}
const blank=()=>({held:null,sustained:null})
let layers,down,pedal,failure,piano,strings
const sounding=voice=>voice.held!==null||voice.sustained!==null
function attack(){
 down=Number($('velocity').value)
 piano.held=down
 if(layers&&failure==='ready')strings.held=Velocity.send(stringsCurve,down)
}
function release(){
 down=null
 for(const voice of [piano,strings]){
  // Only the latest sustained strike per instrument is shown in this single-key view.
  if(pedal&&voice.held!==null)voice.sustained=voice.held
  voice.held=null
 }
}
function clearPlaying(){
 down=null
 pedal=false
 piano=blank()
 strings=blank()
}
function describe(id){
 document.querySelectorAll('.stage').forEach(button=>button.setAttribute('aria-pressed',button.id===id))
 const [title,copy,link,url]=parts[id]
 $('part').textContent=title
 $('description').textContent=copy
 $('related').textContent=link+' ↗'
 $('related').href=url
}
function wire(id,shape){
 $(id).setAttribute('d',shape)
}
function setup(two,stopped=false){
 layers=two
 clearPlaying()
 failure='ready'
 $('velocity').value=90
 $('layerBuild').setAttribute('aria-pressed',two)
 $('oneBuild').setAttribute('aria-pressed',!two)
 $('strings').hidden=$('fault').hidden=!two
 $('goal').textContent=two?'Next build · Check independence':'First build · Play and reopen'
 $('check').textContent=two?'Sustain both sounds, release C4 and stop the strings. The piano should keep ringing. Restore the strings and play a fresh note.':'Play one native VST3, edit it and reopen the saved sound on Debian and Windows 11. Add a second instrument once that works.'
 $('study').textContent=two?'Explore worker recovery ↗':'Try the setup walkthrough ↗'
 $('study').href=two?'audio-engine.html':'first-sound.html'
 wire('branches',two?'M6 19H24C36 19 34 6 46 6H65M24 19C36 19 34 32 46 32H65':'M6 19H65')
 $('branchA').setAttribute('cy',two?6:19)
 $('branchB').setAttribute('visibility',two?'visible':'hidden')
 wire('toPiano',two?'M0 130C32 130 28 62 64 62':'M0 130H64')
 wire('toStrings',two?'M0 130C32 130 28 198 64 198':'')
 wire('fromPiano',two?'M0 62C36 62 32 130 64 130':'M0 130H64')
 wire('fromStrings',two?'M0 198C36 198 32 130 64 130':'')
 describe(two?'strings':'route')
 attack()
 if(stopped){
  pedal=true
  release()
  changeWorker()
 }else render()
}
function changeWorker(){
 if(failure==='ready'){
  failure='stopped'
  strings=blank()
 }else if(failure==='stopped')failure='prepared'
 else failure='ready'
 describe('strings')
 render(failure==='ready'?'Strings enabled. Only a new strike at velocity 80 or above can start them.':'')
}
function label(voice,rest){
 if(voice.held!==null)return 'Playing · Velocity '+voice.held
 if(voice.sustained!==null)return 'Sustained · Velocity '+voice.sustained
 return rest
}
function instruction(){
 if(failure==='stopped')return sounding(piano)?'The strings stopped. The piano continues on its own.':'The strings are offline. A new note can still play the piano.'
 if(failure==='prepared')return 'Replacement ready and muted. Enable it when you want to play the strings again.'
 if(down!==null){
  if(Number($('velocity').value)!==down)return 'Velocity changes on the next strike. Release C4, then play it again.'
  if(layers&&down<80)return 'Piano only on this strike. The strings start at 80. Try 90 on the next press.'
  if(pedal)return 'Release C4 while the pedal is down. Watch the instrument signals continue.'
  return 'C4 is held. Press the pedal, then release C4 to see what keeps playing.'
 }
 if(sounding(piano))return 'The key is up. Lift the pedal to release the sustained sound.'
 return 'Choose a velocity and hold C4.'+(layers?' Try 79, then 90 to see where strings enter.':'')
}
function render(message=''){
 $('value').textContent=$('velocity').value
 $('key').textContent=down===null?'Hold C4':'Release C4'
 $('pedal').textContent=pedal?'Lift pedal':'Press pedal'
 $('pedal').setAttribute('aria-pressed',pedal)
 $('pedalState').textContent=pedal?'Sustain down':'Sustain up'
 $('inputState').textContent=down===null?'Key released':'C4 · Velocity '+down
 $('routeName').textContent=layers?'Two layers':'One layer'
 const attacks=Number(piano.held!==null)+Number(strings.held!==null)
 $('routeState').textContent=attacks===0?'Waiting for C4':attacks===1?'C4 to piano':'C4 to both'
 $('pianoState').textContent=label(piano,'Ready')
 $('stringsState').textContent=failure==='stopped'?'Worker stopped':failure==='prepared'?'Recovered · Muted':
  label(strings,down!==null&&down<80?'Below threshold':'Ready')
 $('strings').classList.toggle('warning',failure!=='ready')
 const count=Number(sounding(piano))+Number(sounding(strings))
 $('mainState').textContent=['Silent','Piano only','Piano + strings'][count]
 const on=(ids,active)=>ids.forEach(id=>$(id).classList.toggle('on',active))
 on(['input','incoming','route'],down!==null)
 on(['toPiano'],piano.held!==null)
 on(['toStrings'],strings.held!==null)
 on(['piano','fromPiano'],sounding(piano))
 on(['strings','fromStrings'],sounding(strings))
 on(['main'],count>0)
 $('fault').textContent={ready:'Stop strings',stopped:'Prepare recovery',prepared:'Enable for new notes'}[failure]
 $('fault').classList.toggle('recover',failure!=='ready')
 $('message').textContent=message||instruction()
}
document.querySelectorAll('.stage').forEach(button=>button.onclick=()=>describe(button.id))
$('key').onclick=()=>{
 if(down===null)attack()
 else release()
 render()
}
$('pedal').onclick=()=>{
 pedal=!pedal
 if(!pedal)piano.sustained=strings.sustained=null
 render()
}
$('velocity').oninput=()=>render()
$('panic').onclick=()=>{
 clearPlaying()
 render('Panic cleared the key, pedal and all signal paths. Play a fresh note when ready.')
}
$('fault').onclick=changeWorker
$('reset').onclick=()=>setup(layers)
function openMode(){
 setup(['#layers','#failure'].includes(location.hash),location.hash==='#failure')
}
$('oneBuild').onclick=()=>{if(layers)location.hash='single'}
$('layerBuild').onclick=()=>{if(!layers)location.hash='layers'}
window.addEventListener('hashchange',openMode)
openMode()
