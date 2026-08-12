// One hypothetical key attack in the selected Rack scene. The layer is edited on a copy.
function showVelocityEditor({layer,layers,sceneName,boards,note,render}){
 const dialog=document.getElementById('velocity-editor')
 const find=s=>dialog.querySelector(s)
 const {ramp,send,normalize,curves,points,limit}=Velocity
 const props=['min','max','curve','gradual','full','fixed']
 const t={...layer}
 const board=t.k,channel=t.channel||1
 const first=board?36:21,last=board?96:108
 const visible=layers.filter(item=>item===layer||item.on&&item.k===board)
 let v=90,key=limit(60,t.lo,t.hi)
 dialog.style.setProperty('--accent',t.c)
 dialog.innerHTML=`
 <div class="between vh">
  <div><div class="eyebrow">${sceneName} · ${boards[board]}</div>
   <h2 id="velocity-title">Velocity response <span>· ${t.name}</span></h2>
  </div>
  <button class="secondary" id="restore">Reset edits</button>
 </div>
 <div class="vbody">
  <section class="vgraph">
   <div class="between"><span>Velocity sent</span><div class="row"><span class="raw">Played</span><span class="mapped">${t.name}</span></div></div>
   <svg id="response" viewBox="0 0 600 253" role="img" aria-label="Velocity response with the test attack highlighted"></svg>
   <div class="between"><label for="strike">Played velocity <output id="inputV"></output></label><span id="resultV"></span></div>
   <input id="strike" type="range" min="1" max="127" value="${v}">
   <div class="between test-row"><label>Test key <select id="played">${Array.from({length:last-first+1},(_,k)=>`<option value="${k+first}">${note(k+first)}</option>`).join('')}</select></label>
    <div class="row" id="samples" aria-label="Test velocities"></div>
   </div>
  </section>
  <section class="voptions">
   <div class="eyebrow">Trigger range</div>
   <div class="bounds">
    <label>Minimum<input type="number" id="low" min="1" max="127"></label>
    <label>Maximum<input type="number" id="high" min="1" max="127"></label>
   </div>
   <label class="vrow">Curve<select id="shape">${curves.map(c=>`<option>${c}</option>`).join('')}</select></label>
   <div id="entry">
    <div class="eyebrow">Layer entry</div>
    <div class="row"><button id="direct">Immediate</button><button id="ease">Gradual</button></div>
    <label class="vrow" id="reachRow">End of ramp<input type="number" id="reach"></label>
   </div>
   <label class="vrow" id="constantRow">Fixed velocity<input type="number" id="constant" min="1" max="127"></label>
   <p id="explain"></p>
  </section>
 </div>
 <div class="vpreview">
  <div class="between"><h3>One key press</h3><span id="origin"></span></div>
  <div id="outputs" class="scroll" aria-live="polite"></div>
 </div>
 <div class="between vbottom">
  <small>Silent preview · Values are MIDI velocities. Faders stay unchanged.</small>
  <div class="row"><button class="secondary" id="discard">Cancel</button><button class="primary" id="apply">Apply to layer</button></div>
 </div>`
 const x=n=>38+(n-1)*540/126,y=n=>221-(n-1)*205/126
 const settings={low:'min',high:'max',reach:'full',constant:'fixed'}
 function draw(){
  const start=x(t.min),end=x(t.max)
  const curve=points(t,540,205)
  const value=send(t,v)
  const path=`<g transform="translate(38 16)">
   <polygon points="${start-38},205 ${curve.join(' ')} ${end-38},205" fill="url(#vShade)"/>
   <polyline points="${curve.join(' ')}" fill="none" stroke="${t.c}" stroke-linejoin="round" stroke-width="3.3"/></g>`
  const grid=[1,16,32,48,64,80,96,112,127].map(n=>`
   <path d="M${x(n)} 16V221 M38 ${y(n)}H578" stroke="#28313d"/>
   <text x="${x(n)}" y="243">${n}</text>
   <text x="17" y="${y(n)+4}">${n}</text>`).join('')
  const guide=ramp(t)?`<rect x="${start}" y="16" width="${x(t.full)-start}" height="205" fill="${t.c}" opacity=".08"/>
   <path d="M${x(t.full)} 16V221" stroke="${t.c}" stroke-dasharray="4 6" opacity=".6"/>`:''
  const anchors=[...new Set([t.min,t.max,...(ramp(t)?[t.full]:[])])].map(n=>`<circle cx="${x(n)}" cy="${y(send(t,n))}" r="4.5" fill="${t.c}" stroke="#10141a" stroke-width="1.5"/>`).join('')
  find('#response').innerHTML=`
   <defs><linearGradient id="vShade" x2="0" y2="1"><stop stop-color="${t.c}" stop-opacity=".3"/><stop offset="1" stop-color="${t.c}" stop-opacity=".045"/></linearGradient></defs>
   ${grid}${guide}
   <path d="M38 221L578 16" stroke="#8292a6" stroke-width="1.6" stroke-dasharray="5 5"/>
   ${path}${anchors}
   <path d="M${x(v)} 16V221" stroke="#ffce88" stroke-width="1.5" stroke-dasharray="4 4"/>
   ${value===null?'':`<path d="M38 ${y(value)}H${x(v)}" stroke="#ffce88" stroke-dasharray="4 4"/>
    <circle cx="${x(v)}" cy="${y(value)}" r="10" fill="#ffce8835"/>
    <circle cx="${x(v)}" cy="${y(value)}" r="5.5" fill="#ffce88" stroke="#141920" stroke-width="2"/>`}`
 }
 function result(item){
  if(!item.on)return 'Standby'
  if(item.channel&&item.channel!==channel)return 'Channel '+item.channel
  if(key<item.lo||key>item.hi)return 'Outside keys'
  if(key+item.transpose<0||key+item.transpose>127)return 'Outside pitch'
  return send(item,v)??(v<item.min?'Below '+item.min:'Above '+item.max)
 }
 function preview(){
  draw()
  find('#played').value=key
  find('#strike').value=v
  find('#inputV').textContent=v
  const value=send(t,v)
  find('#resultV').textContent=value===null?'Outside range':'Curve output  '+value
  find('#origin').textContent=`${boards[board]} · Ch ${channel} · ${note(key)} · Velocity ${v}`
  const sample=[...new Set([Math.max(1,t.min-1),t.min,...(ramp(t)?[t.full]:[]),t.max,...(t.max<127?[t.max+1]:[])])]
  find('#samples').replaceChildren(...sample.map(n=>{
   const btn=document.createElement('button')
   btn.setAttribute('aria-pressed',v===n);btn.textContent=n
   btn.setAttribute('aria-label','Try velocity '+n)
   btn.onclick=()=>{v=n;preview();find('#samples [aria-pressed=true]')?.focus({preventScroll:true})}
   return btn
  }))
  const outputs=find('#outputs')
  outputs.innerHTML=visible.map(item=>{
   const a=item===layer?t:item
   const value=result(a)
   return `<div class="vout" style="--color:${a.c}">
    <div class="between"><span>${a.name}</span><b>${value}</b></div>
    <div><i style="width:${typeof value==='number'?value*100/127:0}%"></i></div>
   </div>`
  }).join('')
 }
 function sync(){
  normalize(t)
  for(const [id,prop] of Object.entries(settings))find('#'+id).value=t[prop]
  find('#low').max=t.max;find('#high').min=t.min
  find('#reach').min=Math.min(t.min+1,t.max);find('#reach').max=t.max
  find('#shape').selectedIndex=t.curve
  const fixed=t.curve===3
  const possible=t.min>1&&t.min<t.max
  find('#entry').hidden=fixed||!possible
  find('#constantRow').hidden=!fixed
  find('#direct').setAttribute('aria-pressed',!t.gradual)
  find('#ease').setAttribute('aria-pressed',t.gradual)
  find('#reachRow').hidden=!ramp(t)
  const hint=fixed?`Every attack in this range sends ${t.fixed}.`:
   t.min===t.max?`Only a strike at ${t.min} passes.`:
   ramp(t)?`Enter at velocity 1. Reach the selected curve at ${t.full}.`:
   t.min===1?'The layer starts at the softest strike.':'Use the selected curve as soon as the layer enters.'
  find('#explain').textContent=hint+(fixed?'':[
   ' Linear keeps the original touch.',' Soft raises quieter strikes.',' Hard requires a stronger strike for the same output.'
  ][t.curve])
  preview()
 }
 for(const [id,prop] of Object.entries(settings)){
  const field=find('#'+id)
  field.onchange=()=>{
   if(field.value!==''){
    const value=limit(Math.round(+field.value),+field.min,+field.max)
    if(prop==='min')Velocity.setRange(t,value,t.max)
    else if(prop==='max')Velocity.setRange(t,t.min,value)
    else t[prop]=value
   }
   sync()
  }
  field.onkeydown=e=>{if(e.key==='Enter')field.blur()}
 }
 find('#shape').onchange=e=>{t.curve=e.target.selectedIndex;sync()}
 find('#direct').onclick=()=>{t.gradual=false;sync()}
 find('#ease').onclick=()=>{t.gradual=true;sync()}
 find('#strike').oninput=e=>{v=+e.target.value;preview()}
 find('#played').onchange=e=>{key=+e.target.value;preview()}
 const svg=find('#response')
 function seek(e){
  const r=svg.getBoundingClientRect()
  v=limit(1+Math.round(((e.clientX-r.left)*600/r.width-38)*126/540),1,127)
  preview()
 }
 svg.onpointerdown=e=>{if(e.button===0){svg.setPointerCapture(e.pointerId);seek(e)}}
 svg.onpointermove=e=>{if(svg.hasPointerCapture(e.pointerId))seek(e)}
 find('#restore').onclick=()=>{Object.assign(t,layer);sync()}
 find('#discard').onclick=()=>dialog.close()
 find('#apply').onclick=()=>{
  for(const k of props)layer[k]=t[k]
  dialog.close();render()
  document.querySelector('.editVelocity').focus({preventScroll:true})
 }
 sync()
 dialog.showModal()
}
