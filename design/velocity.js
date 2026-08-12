// Shared by the Rack and the single-note study. null means "no attack".
const Velocity=(()=>{
 const curves=['Linear','Soft','Hard','Fixed']
 const limit=(value,min,max)=>Math.max(min,Math.min(max,value))
 function normalize(t){
  t.full=limit(t.full,Math.min(t.min+1,t.max),t.max)
 }
 function setRange(t,low,high){
  if(t.min===1||t.min===t.max||t.full<=low)t.full=low+30
  t.min=low;t.max=high
  normalize(t)
 }
 function ramp(t){
  return t.gradual&&t.curve!==3&&t.min>1&&t.min<t.max
 }
 function send(t,v){
  if(!Number.isInteger(v)||v<1||v>127||v<t.min||v>t.max)return null
  if(t.curve===3)return t.fixed
  const raw=ramp(t)&&v<t.full?1+(v-t.min)*(t.full-1)/(t.full-t.min):v
  const u=(raw-1)/126
  const shape=t.curve===1?Math.sqrt(u):t.curve===2?u*u:u
  return limit(Math.round(1+126*shape),1,127)
 }
 function points(t,w,h){
  const pairs=[]
  for(let v=t.min;v<=t.max;v++){
   pairs.push(((v-1)*w/126).toFixed(2)+','+((127-send(t,v))*h/126).toFixed(2))
  }
  return pairs
 }
 function mini(t){
  const path=points(t,220,84)
  const start=(t.min-1)*220/126,end=(t.max-1)*220/126
  return `<svg viewBox="0 0 220 84" preserveAspectRatio="none" aria-hidden="true">
    <path d="M0 0H220V84H0ZM55 0V84M110 0V84M165 0V84M0 21H220M0 42H220M0 63H220" fill="none" stroke="#282d34"/>
    <path d="M0 84L220 0" fill="none" stroke="#525c68" stroke-dasharray="4 5"/>
    <polygon points="${start},84 ${path.join(' ')} ${end},84" fill="${t.c}" opacity=".14"/>
    <polyline points="${path.join(' ')}" fill="none" stroke="${t.c}" stroke-width="2"/>
    ${[path[0],path[path.length-1]].map(xy=>`<circle transform="translate(${xy})" r="3" fill="${t.c}"/>`).join('')}
   </svg>`
 }
 return {curves,normalize,setRange,ramp,send,points,mini,limit}
})()
