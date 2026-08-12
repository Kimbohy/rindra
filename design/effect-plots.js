// Only graphs. No audio endpoint, microphone or external scripts.
const EffectPlots=(()=>{
 const cream='#fff3ce',mint='#66e6c0',blue='#8daed9',amber='#ffb76e'
 const {sin,cos,PI,log10,abs,max,min,exp}=Math
 const norm=(v,limit=1)=>max(0,min(limit,v))
 const noise=i=>{const f=sin(i*127.1+311.7)*43758.5453;return f-Math.floor(f)}
 function bounds(width,height){
  const left=width<550?31:49,top=20
  return {left,top,w:width-2*left,h:height-top-31}
 }
 function draw(canvas,id,p,view,color){
  const {width:W,height:H}=canvas.getBoundingClientRect()
  if(!W||!H)return ''
  const scale=Math.min(devicePixelRatio,2)
  if(canvas.width!==Math.round(W*scale)||canvas.height!==Math.round(H*scale)){
   canvas.width=Math.round(W*scale);canvas.height=Math.round(H*scale)
  }
  const c=canvas.getContext('2d')
  c.setTransform(scale,0,0,scale,0,0)
  c.clearRect(0,0,W,H)
  c.font=(W<550?'10':'11')+'px "Noto Sans",sans-serif'
  c.textBaseline='middle'
  const {left:L,top:T,w,h}=bounds(W,H),R=L+w,B=T+h
  function label(x,y,v,align='center',ink='#96a6ba'){
   c.fillStyle=ink;c.textAlign=align;c.fillText(v,x,y)
  }
  function line(x,y,x2,y2,stroke='#25313c',width=1){
   c.beginPath();c.moveTo(x,y);c.lineTo(x2,y2);c.strokeStyle=stroke;c.lineWidth=width;c.stroke()
  }
  function path(points,stroke,width=1.4,fill=null,base=B){
   c.beginPath()
   points.forEach(([x,y],i)=>i?c.lineTo(x,y):c.moveTo(x,y))
   if(fill){
    c.save();c.lineTo(points[points.length-1][0],base);c.lineTo(points[0][0],base)
    c.closePath();c.fillStyle=fill;c.fill();c.restore()
    if(stroke)return path(points,stroke,width)
   }
   if(stroke){c.strokeStyle=stroke;c.lineWidth=width;c.stroke()}
  }
  function gradient(top,bottom){
   const g=c.createLinearGradient(0,T,0,B)
   g.addColorStop(0,top);g.addColorStop(1,bottom)
   return g
  }
  function clip(x=L,y=T,width=w,height=h){
   c.save();c.beginPath();c.rect(x,y,width,height);c.clip()
  }
  if(id==='eq'){
   const x=f=>L+log10(f/20)*w/3,y=db=>T+(20-db)*h/40,sy=db=>T-db*h/80
   const ticks=W<550?[20,100,500,2000,5000,20000]:[20,30,50,70,100,150,200,300,500,700,1000,1500,2000,3000,5000,7000,10000,15000,20000]
   for(const f of ticks){
    const pos=x(f)
    line(pos,T,pos,B,[100,1000,10000].includes(f)?'#354352':'#1c2834')
    if(W<550||![30,70,150,700,1500,7000,15000].includes(f))
     label(pos,B+16,f>=1000?(f/1000)+'k':f)
   }
   for(let db=-15;db<=15;db+=5){
    line(L,y(db),R,y(db),db===0?'#59636f':'#27333f')
    if(h>190||db%10===0){
     label(L-9,y(db),(db>0?'+':'')+db,'right',db===0?cream:'#adb8c7')
     label(R+8,y(db),2*db-40,'left','#84a1c0')
    }
   }
   label(L-9,T,'dB','right',cream);label(R+5,T,W<550?'FS':'dBFS','left',blue)
   label(R+14,B+16,'Hz','left')
   const n=Math.min(1250,Math.ceil(w*1.3))
   const hash=JSON.stringify([p,n])
   if(hash!==view.key){
    view.key=hash
    const filters=p.bands.map(coefficients)
    const peaks=[55,82.41,110,130.8,164.81,220,261.6,329.6,440,523.3,659.3,880,1046,1320,1760,2637,3520,5274]
    view.bins=Array.from({length:n+1},(_,k)=>{
     const t=k/n,f=20*1000**t,omega=2*PI*f/48000
     const levels=filters.map(coeff=>response(coeff,omega))
     const db=levels.reduce((a,b,i)=>p.bands[i].on?a+b:a,p.trim)
     // A stable fictitious piano / strings spectrum, independent of the EQ.
     const harmonics=peaks.reduce((m,hz)=>max(m,exp(-(((f/hz-1)*56)**2))),0)
     const base=-44-28*exp(-(((t-0.03)/0.14)**2))-90*max(0,t-0.59)**1.45+13*harmonics+4*sin(t*54)+2*sin(t*167)+3*cos(t*125)-12*noise(k)+6*noise(Math.floor(k/3))
     return {t,db,base,band:levels[p.selected]}
    })
   }
   const input=[],output=[],curve=[],focus=[]
   view.bins.forEach(({t,db,base,band})=>{
    const pos=L+t*w
    const val=base+2.4*sin(39*t+view.time*3)+1.3*sin(t*660-view.time*5)+1.8*cos(view.time*4+t*85)
    input.push([pos,sy(val)])
    output.push([pos,sy(val+db)])
    curve.push([pos,y(db)])
    focus.push([pos,y(band)])
   })
   clip()
   if(view.input)path(input,'#91aed2b8',1,gradient('#79a6ed55','#475d8c22'))
   if(view.output)path(output,'#58e4c2aa',1,gradient('#63f4d585','#1a987836'))
   if(p.bands[p.selected].on){
    const ink=color(p.selected)
    path(focus,null,0,ink+'33',y(0))
    c.setLineDash([4,4]);path(focus,ink+'cc',1.3);c.setLineDash([])
   }
   c.shadowBlur=7;c.shadowColor='#ffe7a556';path(curve,cream,2.3)
   c.restore()
   return
  }
  if(id==='reverb'){
   const span=Math.max(0.5,Math.ceil((p.decay+p.predelay/1000)*2)/2)
   const x=t=>L+w*t/span,y=db=>T+h*(6-db)/72
   const start=p.predelay/1000
   const count=W<550?4:8
   for(let i=0;i<=count;i++){
    const t=span*i/count
    line(x(t),T,x(t),B)
    label(x(t),B+16,+t.toFixed(2)+' s')
   }
   for(let db=-60;db<=0;db+=12){
    line(L,y(db),R,y(db));label(L-7,y(db),db,'right')
   }
   label(L-7,T,'dB','right')
   const end=start+p.decay,transition=start+0.012+p.size*0.0009
   const upper=[],high=[]
   clip()
   for(let i=0;i<=w;i++){
    const t=i*span/w
    if(t<start)continue
    const db=p.level-60*(t-start)/p.decay
    upper.push([L+i,y(db)])
    high.push([L+i,y(db-42*p.damping*(t-start)/p.decay/100)])
    if(t>=transition&&noise(i+9)<0.27+0.0073*p.diffusion)
     line(L+i,B,L+i,y(db-noise(i)*17),'#ae94ff99',1.2)
   }
   path(upper,'#d5beff',2,gradient('#bba2ff3d','#846cfe08'))
   for(let i=0;i<12;i++){
    const t=start+(transition-start)*i/12
    line(x(t),B,x(t),y(p.level-60*(t-start)/p.decay-11*noise(i)),amber,2)
   }
   c.setLineDash([6,4]);path(high,mint,1.6);c.setLineDash([])
   line(x(end),T,x(end),B,'#c7a2ff80')
   c.restore()
   return `${p.predelay} ms pre-delay · ${p.decay.toFixed(1)} s decay`
  }
  const isComp=id==='compressor'
  const split=isComp&&W>=610,offset=split?L+w*0.36:L
  const rightW=R-offset
  const transfer=db=>{
   const excess=db-p.threshold,r=1-1/p.ratio
   if(p.knee>0&&abs(excess)<p.knee/2)return r*(excess+p.knee/2)**2/(2*p.knee)
   return max(0,excess)*r
  }
  if(split){
   const span=w*0.29
   const x=db=>L+span*(db+60)/60,y=db=>B-h*(db+60)/60
   for(let db=-60;db<=0;db+=15){
    line(L,y(db),L+span,y(db));line(x(db),T,x(db),B)
    label(L-8,y(db),db,'right');label(x(db),B+16,db)
   }
   clip(L,T,span,h)
   c.setLineDash([4,4]);line(L,B,L+span,T,'#6a7887');c.setLineDash([])
   const curve=Array.from({length:241},(_,i)=>{
    const db=i*0.25-60;return [x(db),y(db-transfer(db)+p.makeup)]
   })
   path(curve,amber,2.5,gradient('#ffba752d','#ffba7507'))
   line(x(p.threshold),B,x(p.threshold),T,'#ffbb7775')
   c.beginPath();c.arc(x(p.threshold),y(p.threshold-transfer(p.threshold)+p.makeup),4.5,0,Math.PI*2)
   c.fillStyle=amber;c.fill()
   c.restore()
   label(L+8,T+10,'Transfer · dB','left',amber)
  }
  // Synthetic repeating peaks sampled at millisecond intervals for the preview.
  const samples=2000,src=[],input=[],out=[],reduction=[]
  const y=db=>T+h*(6-db)/54
  for(let i=0;i<=samples+10;i++){
   const beat=Math.floor(i/250),phase=i%250
   src.push(-33+4*sin(i/55)+2*cos(i/11)+[29,17,25,31,19,34,23,30,20][beat]*exp(-phase/105)+1.5*sin(i*0.5))
  }
  for(let i=0;i<=4;i++){
   const x=offset+rightW*i/4
   line(x,T,x,B);label(x,B+16,i*0.5+' s')
  }
  for(let db=-48;db<=0;db+=12){
   line(offset,y(db),R,y(db));label(offset-7,y(db),db,'right')
  }
  let gr=0,peak=0
  for(let i=0;i<samples;i++){
   const x=offset+rightW*i/samples
   const db=src[i]+(isComp?0:p.drive)
   let target=0
   if(isComp)target=transfer(db)
   else for(let j=0;j<=Math.round(p.lookahead);j++)target=max(target,src[i+j]+p.drive-p.ceiling)
   const tau=target>gr?(isComp?p.attack:0):p.release
   gr=tau?gr+(target-gr)*(1-exp(-1/tau)):target
   peak=max(peak,gr)
   input.push([x,y(db)]);out.push([x,y(db-gr+(isComp?p.makeup:0))]);reduction.push([x,y(-gr)])
  }
  clip(offset,T,rightW,h)
  path(input,blue,1.3,gradient('#82acf761','#668cd510'))
  path(out,mint,1.4,gradient('#68e4c865','#26c69c11'))
  if(isComp)path(reduction,amber,1.8)
  else{
   c.setLineDash([6,3]);line(offset,y(p.ceiling),R,y(p.ceiling),amber,2);c.setLineDash([])
   label(R-4,y(p.ceiling)-12,p.ceiling+' dB','right',amber)
  }
  c.restore()
  return (isComp?'':p.lookahead*48+' frames · ')+peak.toFixed(1)+' dB max reduction'
 }
 // W3C Audio EQ Cookbook biquads at 48 kHz. Evaluate only the magnitude for the display.
 function coefficients(b){
  const w=2*PI*b.freq/48000,c=cos(w),a=sin(w)/(2*b.q),A=10**(b.gain/40)
  const u=A+1,v=A-1,s=2*Math.sqrt(A)*a
  switch(b.type){
   case 'lowCut':return [(1+c)/2,-1-c,(1+c)/2,1+a,-2*c,1-a]
   case 'highCut':return [(1-c)/2,1-c,(1-c)/2,1+a,-2*c,1-a]
   case 'notch':return [1,-2*c,1,1+a,-2*c,1-a]
   case 'lowShelf':return [A*(u-v*c+s),2*A*(v-u*c),A*(u-v*c-s),u+v*c+s,-2*(v+u*c),u+v*c-s]
   case 'highShelf':return [A*(u+v*c+s),-2*A*(v+u*c),A*(u+v*c-s),u-v*c+s,2*(v-u*c),u-v*c-s]
   default:return [1+a*A,-2*c,1-a*A,1+a/A,-2*c,1-a/A]
  }
 }
 function response(b,w){
  const power=k=>(b[k+1]+(b[k]+b[k+2])*cos(w))**2+((b[k]-b[k+2])*sin(w))**2
  return 10*log10(max(1e-20,power(0))/max(1e-20,power(3)))
 }
 return {draw,bounds}
})()
