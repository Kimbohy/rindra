// Silent design study. Each processor and each mix owns its two comparison slots.
const EffectEditor=(()=>{
 const dialog=document.querySelector('#editor')
 const $=s=>dialog.querySelector(s)
 const all=s=>[...dialog.querySelectorAll(s)]
 const clone=o=>JSON.parse(JSON.stringify(o))
 const palette=['#68b4ff','#ac99ff','#fcac68','#67ebc4','#ff89aa','#e4d475','#85e3ff','#e7a9fa']
 const types={bell:'Bell',lowShelf:'Low shelf',highShelf:'High shelf',lowCut:'Low cut',highCut:'High cut',notch:'Notch'}
 const usesGain=b=>['bell','lowShelf','highShelf'].includes(b.type)
 const band=(freq,gain=0,q=1,type='bell')=>({freq,gain,q,type,on:true})
 const eq=(name,bands,trim=0)=>({name,bands,trim,selected:Math.min(2,bands.length-1)})
 const room=(name,decay,predelay,size,damping,diffusion,level)=>({name,decay,predelay,size,damping,diffusion,level})
 const comp=(name,threshold,ratio,attack,release,knee,makeup)=>({name,threshold,ratio,attack,release,knee,makeup})
 const limit=(name,drive,ceiling,release,lookahead)=>({name,drive,ceiling,release,lookahead})
 const effects=[
  {id:'reverb',icon:'room',name:'Reverb',color:'#bfabff',presets:[
   room('Concert room',1.6,24,65,48,80,-3),room('Small studio',0.8,8,25,63,64,-6),room('Wide hall',3.2,48,92,32,90,-4),room('Dark chamber',2.4,14,49,80,67,-2)
  ],controls:['decay','predelay','size','damping','diffusion','level']},
  {id:'eq',icon:'eq',name:'EQ',title:'Parametric EQ',color:'#69e5be',presets:[
   eq('Piano & strings',[band(38,0,0.71,'lowCut'),band(105,2.5,0.78,'lowShelf'),band(310,-4.5,1.45),band(1250,2.8,1.1),band(3600,-2.2,2.2),band(9200,3,0.71,'highShelf')]),
   eq('Warm monitor',[band(50,0,0.71,'lowCut'),band(180,2,0.71,'lowShelf'),band(2900,-2.5,1.3),band(8400,-3,0.71,'highShelf')]),
   eq('Organ presence',[band(70,0,0.71,'lowCut'),band(400,-1.5),band(2100,3.2,1.2),band(12000,0,0.71,'highCut')]),
   eq('Flat',[band(100,0,0.71,'lowShelf'),band(320),band(1000),band(3100),band(10000,0,0.71,'highShelf')])
  ],controls:['freq','gain','q','trim']},
  {id:'compressor',icon:'comp',name:'Compressor',color:'#ffbb77',presets:[
   comp('Piano control',-18,3,18,160,6,2),comp('Light touch',-12,1.6,30,260,10,1),comp('Even strings',-24,4,10,350,8,4),comp('Firm attack',-16,6,2,80,2,0)
  ],controls:['threshold','ratio','attack','release','knee','makeup']},
  {id:'limiter',icon:'limit',name:'Limiter',color:'#97c9ff',presets:[
   limit('Live peaks',3,-1,90,1),limit('More headroom',0,-3,160,2),limit('Dense mix',6,-1.5,230,5)
  ],controls:['drive','ceiling','release','lookahead']}
 ]
 // Custom presets live in this tab and can be reused by the other mix.
 effects.forEach(item=>item.factoryCount=item.presets.length)
 // Label, unit, minimum, maximum, step, double-click value, use a logarithmic dial.
 const specs={
  freq:['Frequency','Hz',20,20000,1,1000,true],gain:['Gain','dB',-18,18,0.1,0],q:['Width · Q','',0.1,16,0.01,1,true],trim:['Output','dB',-12,12,0.1,0],
  decay:['Decay','s',0.2,8,0.1,1.6,true],predelay:['Pre-delay','ms',0,150,1,20],size:['Room size','%',1,100,1,50],damping:['Damping','%',0,100,1,50],diffusion:['Diffusion','%',0,100,1,75],level:['Return','dB',-36,6,0.5,0],
  threshold:['Threshold','dB',-48,0,0.5,-18],ratio:['Ratio',':1',1,20,0.1,3,true],attack:['Attack','ms',0.1,100,0.1,15,true],release:['Release','ms',10,1200,1,150,true],knee:['Knee','dB',0,24,0.5,6],makeup:['Makeup','dB',-12,18,0.5,0],
  drive:['Input','dB',-12,18,0.5,0],ceiling:['Ceiling','dB',-12,0,0.1,-1],lookahead:['Lookahead','ms',0.5,10,0.5,1]
 }
 const createMix=i=>effects.map((fx,j)=>{
  const a=fx.presets[i&&j!==3?1:0]
  return {id:fx.id,slot:0,versions:[clone(a),clone(a)]}
 })
 const active=unit=>unit.versions[unit.slot]
 function summary(unit){
  const p=active(unit)
  if(unit.id==='eq')return p.bands.length+(p.bands.length===1?' band':' bands')
  if(unit.id==='compressor')return p.threshold+' dB · '+p.ratio+':1'
  if(unit.id==='limiter')return p.lookahead+' ms ahead'
  return p.decay+' s decay'
 }
 let mix,index,fx,unit,notify,view,p,frame=0,last=0
 const selected=()=>p.bands[p.selected]
 const owner=key=>['freq','gain','q'].includes(key)?selected():p
 const color=i=>palette[i%palette.length]
 const clamp=(v,min,max)=>Math.min(max,Math.max(min,v))
 const isEQ=()=>fx.id==='eq'
 function dial(key){
  const [label,u,min,max,step]=specs[key]
  return `<div class="dial" data-key="${key}">
   <label for="n-${key}">${label}</label>
   <div class="knob" role="slider" tabindex="0" aria-label="${label}" aria-valuemin="${min}" aria-valuemax="${max}" title="Drag vertically or use arrow keys. Double-click to reset."><i></i></div>
   <div class="value"><input type="number" id="n-${key}" min="${min}" max="${max}" step="${step}" aria-label="${label} value" inputmode="decimal"><span>${u}</span></div>
  </div>`
 }
 const legends={
  eq:[['Input','#83a6d2'],['Output','#5bd8bd'],['Response','#fff4d3']],
  reverb:[['Early reflections','#ffd291'],['Reverb tail','#bda7ff'],['Highs','#79e6d0']],
  compressor:[['Input','#809fc5'],['Output','#6ee6c1'],['Reduction','#ffbb77']],
  limiter:[['Input','#809fc5'],['Output','#6ee6c1'],['Ceiling','#ffbb77']]
 }
 function open(bus,j,name,onChange){
  mix=bus;index=j;fx=effects[j];unit=mix.units[j];notify=onChange
  p=active(unit)
  view={time:0,frozen:matchMedia('(prefers-reduced-motion: reduce)').matches,input:true,output:true}
  dialog.style.setProperty('--accent',fx.color)
  const legend=legends[fx.id].map(([title,c],i)=>{
   const dot=`<i style="background:${c}"></i>${title}`
   return isEQ()&&i<2?`<button class="trace" data-trace="${title.toLowerCase()}" aria-pressed="true">${dot}</button>`:`<span>${dot}</span>`
  }).join('')
  dialog.innerHTML=`
   <div class="editor-head">
    <div class="titlebar"><img src="logo/rindra.svg" alt="Rindra"><h2 id="editorTitle">${fx.title||fx.name}</h2><span class="mix-label">${name}</span></div>
    <div class="presetbar">
     <select id="preset" aria-label="Effect preset"></select>
     <button id="save-preset" aria-label="Save preset" title="Save a new preset">Save</button>
     <div class="compare"><button data-slot="0" title="Compare A">A</button><button data-slot="1" title="Compare B">B</button></div>
     <button id="copy"></button>
    </div>
    <div class="window"><button id="enabled"></button><button id="close" aria-label="Close editor" title="Close · Esc">×</button></div>
   </div>
   <div class="plot-head">
    <div class="legend">${legend}</div>
    ${isEQ()?'<button id="freeze"></button>':'<span id="reading"></span>'}
   </div>
   <div class="plot">
    <canvas role="img" aria-label="${isEQ()?'Illustrative frequency spectrum and calculated EQ response':fx.name+' response preview'}"></canvas>
    <div class="handles"></div>
   </div>
   ${isEQ()?`<div class="bandbar">
    <div class="bandlist" role="group" aria-label="EQ bands"></div>
    <button id="add">+ Band</button>
   </div>`:''}
   <div class="controls">
    ${isEQ()?`<div class="filter">
     <div class="band-title"><b id="current"></b><button id="band-toggle"></button></div>
     <select id="filter" aria-label="Filter type">${Object.entries(types).map(([key,label])=>`<option value="${key}">${label}</option>`).join('')}</select>
     <button id="remove">Remove band</button>
    </div>`:''}
    <div class="dials">${fx.controls.map(dial).join('')}</div>
   </div>
   <div class="editor-foot">
    <span id="tip">${isEQ()?'Drag a dot · Scroll for Q · Double-click the graph to add a band':'Drag a dial vertically or type a value · Double-click a dial to reset'}</span>
    <span>Silent demo · ${isEQ()?'Simulated spectrum':'Illustrative graph'} · 48 kHz</span>
   </div>
   <dialog id="naming" aria-labelledby="save-title">
    <form>
     <h3 id="save-title">Save ${fx.name} preset</h3>
     <label for="preset-name">Name</label>
     <input id="preset-name" maxlength="38" required autocomplete="off">
     <p>Available in both mixes until you reload this preview.</p>
     <div><button type="button" id="cancel">Cancel</button><button id="store">Save preset</button></div>
    </form>
   </dialog>`
  $('#close').onclick=()=>dialog.close()
  $('#enabled').onclick=()=>{mix.enabled[index]=!mix.enabled[index];sync();notify()}
  $('#preset').onchange=e=>{
   unit.versions[unit.slot]=clone(fx.presets[+e.target.value])
   selectSlot(unit.slot)
  }
  const naming=$('#naming'),field=$('#preset-name')
  $('#save-preset').onclick=()=>{
   field.value=''
   field.setCustomValidity('')
   naming.showModal()
  }
  $('#cancel').onclick=()=>naming.close()
  field.oninput=()=>field.setCustomValidity('')
  $('#naming form').onsubmit=e=>{
   e.preventDefault()
   const name=field.value.trim()
   if(!name||fx.presets.some(item=>item.name.toLowerCase()===name.toLowerCase())){
    field.setCustomValidity(name?'Choose a different preset name.':'Enter a preset name.')
    field.reportValidity()
    return
   }
   p.name=name;p.edited=false
   fx.presets.push(clone(p))
   naming.close()
   selectSlot(unit.slot)
  }
  all('[data-slot]').forEach(b=>b.onclick=()=>selectSlot(+b.dataset.slot))
  $('#copy').onclick=()=>{
   unit.versions[1-unit.slot]=clone(p)
   $('#copy').textContent='Copied'
  }
  all('.dial').forEach(wireDial)
  if(isEQ())wireEQ()
  if(!dialog.open)dialog.showModal()
  selectSlot(unit.slot)
  dialog.scrollTop=0
  observe.disconnect()
  observe.observe($('.plot'))
 }
 function selectSlot(n){
  unit.slot=n;p=active(unit)
  const factory=document.createElement('optgroup'),saved=document.createElement('optgroup')
  factory.label='Factory';saved.label='My presets'
  fx.presets.forEach((item,i)=>(i<fx.factoryCount?factory:saved).append(new Option(item.name,i)))
  const modified=new Option('','edited')
  modified.hidden=modified.disabled=true
  $('#preset').replaceChildren(modified,factory)
  if(saved.children.length)$('#preset').append(saved)
  all('[data-slot]').forEach(b=>b.setAttribute('aria-pressed',+b.dataset.slot===n))
  if(isEQ())buildBands()
  sync();notify()
 }
 function updatePreset(){
  const list=$('#preset')
  list.options[0].textContent=p.name+' *'
  list.value=p.edited?'edited':fx.presets.findIndex(item=>item.name===p.name)
 }
 function edited(){
  p.edited=true
  sync()
 }
 function sync(){
  updatePreset()
  $('#copy').textContent=unit.slot?'B → A':'A → B'
  $('#copy').title='Copy current settings to '+(unit.slot?'A':'B')
  const on=mix.enabled[index]
  $('#enabled').setAttribute('aria-pressed',on)
  $('#enabled').textContent=on?'Active':'Bypassed'
  $('#enabled').title=on?'Bypass effect':'Enable effect'
  if(isEQ())syncBands()
  all('.dial').forEach(syncDial)
  paint()
 }
 function syncDial(el){
  const key=el.dataset.key, [label,u,min,max,step,,log]=specs[key]
  const value=owner(key)[key]
  const norm=log?Math.log(value/min)/Math.log(max/min):(value-min)/(max-min)
  const disabled=key==='gain'&&!usesGain(selected())
  el.style.setProperty('--turn',norm*270+'deg')
  el.classList.toggle('inactive',disabled)
  const dial=el.querySelector('.knob'), input=el.querySelector('input')
  dial.setAttribute('aria-valuenow',value)
  dial.setAttribute('aria-valuetext',disabled?'Unavailable':value+' '+u)
  dial.setAttribute('aria-disabled',disabled)
  dial.tabIndex=disabled?-1:0
  input.disabled=disabled
  if(input!==document.activeElement||disabled)input.value=disabled?'':value.toFixed(step===0.01?2:step<1?1:0)
 }
 function setNumber(key,v){
  const [,,min,max,step]=specs[key]
  if(!Number.isFinite(v))return
  owner(key)[key]=+clamp(Math.round(v/step)*step,min,max).toFixed(2)
 }
 function wireDial(el){
  const key=el.dataset.key, [,,min,max,step,init,log]=specs[key]
  const knob=el.querySelector('.knob'),input=el.querySelector('input')
  const change=v=>{if(!input.disabled){setNumber(key,v);edited()}}
  input.oninput=()=>{if(input.valueAsNumber>=min&&input.valueAsNumber<=max)change(input.valueAsNumber)}
  input.onchange=()=>{change(input.valueAsNumber);input.value=owner(key)[key]}
  input.onblur=()=>syncDial(el)
  input.onkeydown=e=>{if(e.key==='Enter')input.blur()}
  knob.ondblclick=()=>change(init)
  knob.onkeydown=e=>{
   const delta=keyStep(e)
   if(delta){e.preventDefault();change(owner(key)[key]+step*delta)}
   if(['Home','End'].includes(e.key)){e.preventDefault();change(e.key==='Home'?min:max)}
  }
  let y,base
  knob.onpointerdown=e=>{
   if(e.button!==0||input.disabled)return
   knob.focus({preventScroll:true})
   knob.setPointerCapture(e.pointerId)
   y=e.clientY;base=owner(key)[key]
  }
  knob.onpointermove=e=>{
   if(!knob.hasPointerCapture(e.pointerId))return
   const dy=(y-e.clientY)/(e.shiftKey?1200:175)
   change(log?base*(max/min)**dy:base+dy*(max-min))
  }
 }
 function keyStep(e){
  const step=e.shiftKey?10:1
  return ({ArrowUp:step,ArrowRight:step,ArrowLeft:-step,ArrowDown:-step})[e.key]||0
 }
 function paint(){
  if(!dialog.open)return
  const info=EffectPlots.draw($('canvas'),fx.id,p,view,color)
  if(!isEQ())$('#reading').textContent=info
 }
 function animate(t){
  frame=0
  if(!dialog.open||!isEQ()||view.frozen||document.hidden||(!view.input&&!view.output))return
  if(t-last>=55){
   view.time+=Math.min(100,t-last)/1000;last=t
   paint()
  }
  frame=requestAnimationFrame(animate)
 }
 function resume(){
  cancelAnimationFrame(frame)
  frame=requestAnimationFrame(animate)
 }
 const observe=new ResizeObserver(()=>{
  if(!dialog.open)return
  if(isEQ())positionDots()
  paint()
 })
 document.addEventListener('visibilitychange',()=>{if(dialog.open)resume()})
 dialog.addEventListener('close',()=>{
  observe.disconnect()
  cancelAnimationFrame(frame)
  history.replaceState(null,'',location.href.split('#')[0])
  notify()
 })
 function wireEQ(){
  $('#freeze').onclick=()=>{view.frozen=!view.frozen;syncBands();resume()}
  all('.trace').forEach(b=>b.onclick=()=>{
   const k=b.dataset.trace
   view[k]=!view[k]
   b.setAttribute('aria-pressed',view[k])
   paint();resume()
  })
  $('#filter').onchange=e=>{selected().type=e.target.value;edited()}
  $('#band-toggle').onclick=()=>{selected().on=!selected().on;edited()}
  $('#remove').onclick=()=>{
   if(p.bands.length<2)return
   p.bands.splice(p.selected,1)
   p.selected=Math.min(p.selected,p.bands.length-1)
   buildBands();edited()
  }
  $('#add').onclick=()=>{
   // Place the next band in the widest unoccupied frequency interval.
   const xs=[20,...p.bands.map(b=>b.freq),20000].sort((a,b)=>a-b)
   let widest=0,f=1000
   for(let k=1;k<xs.length;k++){
    if(xs[k]/xs[k-1]>widest){widest=xs[k]/xs[k-1];f=Math.sqrt(xs[k]*xs[k-1])}
   }
   addBand(Math.round(f),0)
  }
  $('canvas').ondblclick=e=>{
   const {freq,gain}=pointer(e)
   addBand(Math.round(freq),+gain.toFixed(1))
  }
  resume()
 }
 function pointer(e){
  const r=$('canvas').getBoundingClientRect()
  const {left,top,w,h}=EffectPlots.bounds(r.width,r.height)
  return {freq:20*1000**clamp((e.clientX-r.left-left)/w,0,1),gain:clamp(20-40*(e.clientY-r.top-top)/h,-18,18)}
 }
 function addBand(freq,gain){
  if(p.bands.length>=12)return
  p.selected=p.bands.length
  p.bands.push(band(freq,gain))
  buildBands();edited();revealBand()
 }
 function revealBand(){
  $('.bandlist').children[p.selected].scrollIntoView({block:'nearest',inline:'nearest'})
 }
 function selectBand(i){
  p.selected=i;sync();revealBand()
 }
 function buildBands(){
  $('.bandlist').replaceChildren()
  $('.handles').replaceChildren()
  p.bands.forEach((b,i)=>{
   const chip=document.createElement('button'),dot=document.createElement('button')
   dot.className='handle'
   dot.textContent=i+1
   chip.innerHTML=`<b>${i+1}</b><span></span>`
   for(const el of [chip,dot]){
    el.style.setProperty('--band',color(i))
    el.onclick=()=>selectBand(i)
   }
   dot.onpointerdown=e=>{
    if(e.button!==0)return
    dot.setPointerCapture(e.pointerId)
    selectBand(i)
   }
   dot.onpointermove=e=>{
    if(!dot.hasPointerCapture(e.pointerId))return
    const {freq,gain}=pointer(e)
    setNumber('freq',freq)
    if(usesGain(b))setNumber('gain',gain)
    edited()
   }
   dot.onwheel=e=>{
    if(!e.deltaY)return
    e.preventDefault()
    p.selected=i
    setNumber('q',b.q*(e.deltaY>0?1/1.12:1.12))
    edited()
   }
   dot.onkeydown=e=>{
    const delta=keyStep(e)
    if(!delta)return
    e.preventDefault()
    p.selected=i
    if(e.key==='ArrowLeft'||e.key==='ArrowRight')setNumber('freq',b.freq*1.03**delta+Math.sign(delta)*0.5)
    else if(e.altKey||!usesGain(b))setNumber('q',b.q+delta*0.05)
    else setNumber('gain',b.gain+delta*0.1)
    edited()
   }
   $('.bandlist').append(chip)
   $('.handles').append(dot)
  })
 }
 function positionDots(){
  const {width,height}=$('canvas').getBoundingClientRect()
  const {left,top,w,h}=EffectPlots.bounds(width,height)
  all('.handle').forEach((dot,i)=>{
   const b=p.bands[i]
   dot.style.left=left+Math.log10(b.freq/20)/3*w+'px'
   dot.style.top=top+(20-(usesGain(b)?b.gain:0))*h/40+'px'
  })
 }
 function syncBands(){
  const b=selected()
  dialog.style.setProperty('--band',color(p.selected))
  $('#freeze').textContent=view.frozen?'Resume':'Freeze'
  $('#freeze').setAttribute('aria-pressed',view.frozen)
  $('#current').textContent='Band '+(p.selected+1)
  $('#band-toggle').textContent=b.on?'On':'Off'
  $('#band-toggle').setAttribute('aria-pressed',b.on)
  $('#band-toggle').setAttribute('aria-label','Enable selected band')
  $('#filter').value=b.type
  $('#remove').disabled=p.bands.length===1
  $('#add').disabled=p.bands.length>=12
  $('#add').title=$('#add').disabled?'12 bands in this preview':'Insert a new bell filter'
  all('.handle').forEach((dot,i)=>{
   const a=p.bands[i],chip=$('.bandlist').children[i]
   for(const el of [chip,dot]){
    el.setAttribute('aria-pressed',i===p.selected)
    el.classList.toggle('off',!a.on)
    el.setAttribute('aria-label',`${el===dot?'Move':'Select'} band ${i+1} · ${types[a.type]} · ${a.freq} Hz${usesGain(a)?' · '+a.gain+' dB':''} · Q ${a.q}${a.on?'':' · Off'}`)
   }
   chip.querySelector('span').textContent=a.freq>=1000?+(a.freq/1000).toFixed(2)+'k':a.freq+' Hz'
  })
  positionDots()
 }
 return {effects,createMix,active,summary,open}
})()
