import {T,mat,box,cyl,sph,poly,tube,grp,tex,R} from './motor.js';
// Máquinas de diseño propio: evocan una época sin copiar logotipos ni modelos reales.
export function arcade(){const g=grp(),red=mat('ar','#A80C18',.26,{coat:.7}),blk=mat('ak','#0A0A0D',.35,{coat:.4});
  const side=[[-.72,0],[.62,0],[.62,2.75],[-.30,2.75],[-.46,2.42],[-.22,2.30],[.04,1.42],[-.62,1.12],[-.72,.98]],inn=[[-.62,.04],[.56,.04],[.56,2.68],[-.24,2.68],[-.40,2.42],[-.12,2.28],[.12,1.40],[-.54,1.08],[-.62,.94]];
  for(const x of[-.70,.70])poly(side,.07,red,[x,0,0],.018,g);poly(inn,1.33,blk,[0,0,0],.01,g);
  const mq=tex(1024,208,(c,w,h)=>{const G=c.createLinearGradient(0,0,0,h);G.addColorStop(0,'#FFD23F');G.addColorStop(1,'#FF5A1F');c.fillStyle=G;c.fillRect(0,0,w,h);c.fillStyle='#7A0A12';c.font='italic 900 150px Arial Black, Impact';c.textAlign='center';c.textBaseline='middle';c.fillText('TITANYX',w/2,h/2+8)});
  const mg=grp([0,-.385,2.575],[-26,0,0],g);const mp=new T.Mesh(new T.PlaneGeometry(1.32,.27),mat('mq','#000',.3,{emit:2.4,ecol:'#fff',map:mq}));mp.rotation.x=Math.PI/2;mg.add(mp);
  const sc=tex(1024,768,(c,w,h)=>{const G=c.createLinearGradient(0,0,0,h);G.addColorStop(0,'#1B0B4B');G.addColorStop(.55,'#C2255C');G.addColorStop(.6,'#0B1030');G.addColorStop(1,'#101A4A');c.fillStyle=G;c.fillRect(0,0,w,h);c.fillStyle='#FFD400';c.beginPath();c.arc(w/2,h*.5,150,Math.PI,0);c.fill();c.strokeStyle='#19E3FF';c.lineWidth=5;for(let i=-12;i<=12;i++){c.beginPath();c.moveTo(w/2+i*26,h*.6);c.lineTo(w/2+i*190,h);c.stroke()}for(let i=0;i<8;i++){const y=h*.6+Math.pow(i/7,2.1)*h*.4;c.beginPath();c.moveTo(0,y);c.lineTo(w,y);c.stroke()}
    c.fillStyle='#fff';c.fillRect(w/2-62,h*.74,124,56);c.fillStyle='#FF2E63';c.fillRect(w/2-46,h*.69,92,44);c.fillStyle='#19E3FF';c.fillRect(w/2-32,h*.705,64,20);c.fillStyle='#111';c.fillRect(w/2-60,h*.8,30,26);c.fillRect(w/2+30,h*.8,30,26);c.fillStyle='#fff';c.font='900 54px Arial Black';c.fillText('1P 004200',50,80)});
  const sg=grp([0,-.066,1.86],[-16.5,0,0],g);const sp=new T.Mesh(new T.PlaneGeometry(1.12,.84),mat('as','#000',.12,{emit:1.9,ecol:'#fff',map:sc,coat:1}));sp.rotation.x=Math.PI/2;sg.add(sp);
  const pg=grp([0,-.30,1.268],[24.5,0,0],g);box([0,0,0],[1.32,.7,.05],mat('ap','#17181F',.3,{coat:.6}),.015,undefined,pg);cyl([-.38,0,.1],.024,.2,mat('ch','#D8D8D8',.15,{metal:1}),0,undefined,pg);sph([-.38,0,.22],.075,mat('jb','#FF1F2D',.16,{coat:1}),pg);
  [[.02,-.06],[.18,-.01],[.34,-.01],[.05,.12],[.21,.17],[.37,.17]].forEach(([x,y],i)=>cyl([x,y,.045],.058,.05,mat('bt'+i%3,['#FFD400','#19D3FF','#FFFFFF'][i%3],.2,{coat:1,emit:.45}),.016,undefined,pg));
  box([0,-.625,.55],[.5,.03,.42],mat('cd','#1E2026',.4),.01,undefined,g);for(const x of[-.1,.1])box([x,-.645,.6],[.07,.02,.13],mat('cs','#FF5A1F',.3,{emit:3.5}),.005,undefined,g);return[g,2.75]}
const mesh2=(g,m,loc,par)=>{const o=new T.Mesh(g,m);o.position.set(...loc);par.add(o);return o};
// Mando propio: cuerpo de una pieza, cruceta redonda y cuatro botones en fila curva.
export function mando(g,loc,rot,sh,bk,cs,palancas){const p=grp(loc,rot,g);const P=[];const n=80;for(let i=0;i<n;i++){const t=i/n*Math.PI*2,c=Math.cos(t),s=Math.sin(t);const x=.74*Math.sign(c)*Math.pow(Math.abs(c),.72);const y=(s>0?.27:.27+.20*Math.pow(Math.abs(c),2.2))*Math.sign(s)*Math.pow(Math.abs(s),.8);P.push([x,y])}
  const sp=new T.Shape(P.map(q=>new T.Vector2(...q)));const G=new T.ExtrudeGeometry(sp,{depth:.07,bevelEnabled:true,bevelSize:.06,bevelThickness:.055,bevelSegments:8,bevelOffset:-.05});G.translate(0,0,-.035);const m=new T.Mesh(G,sh);m.castShadow=m.receiveShadow=true;p.add(m);
  cyl([-.44,.05,.1],.15,.03,bk,.012,undefined,p);cyl([-.44,.05,.12],.12,.03,sh,.012,undefined,p);for(const a of[0,90])box([-.44,.05,.14],[.17,.045,.02],bk,.01,[0,0,a],p);
  [[.30,-.03],[.41,.07],[.54,.10],[.52,-.05]].forEach(([x,y],i)=>cyl([x,y,.1],.052,.05,cs[i%cs.length],.016,undefined,p));box([0,.08,.095],[.2,.04,.02],bk,.01,undefined,p);
  if(palancas)for(const x of[-.18,.18]){cyl([x,-.1,.1],.09,.03,bk,.012,undefined,p);sph([x,-.1,.15],.075,palancas,p,[1,1,.5])}return p}
export function cartucho(){const g=grp(),sh=mat('c1','#2C2A48',.34,{coat:.45}),s2=mat('c2','#1C1B30',.4,{coat:.3}),dk=mat('c3','#0F0E1A',.45),pk=mat('c4','#FF3D8B',.28,{coat:.7,emit:.25}),cr=mat('c5','#EDE3D0',.4,{coat:.3});
  box([0,0,.2],[2.5,1.7,.34],sh,.13,undefined,g,7);poly([[-.62,.36],[.70,.36],[.70,.66],[.34,.72],[-.30,.50],[-.62,.40]],1.7,s2,[.22,0,0],.03,g);
  box([.22,.36,.70],[1.12,.26,.05],dk,.02,undefined,g);box([.22,.36,1.02],[1.0,.16,.7],cr,.05,undefined,g);
  const lb=tex(780,430,(c,w,h)=>{const G=c.createLinearGradient(0,0,w,h);G.addColorStop(0,'#FF7A1E');G.addColorStop(1,'#E0246A');c.fillStyle=G;c.fillRect(0,0,w,h);c.fillStyle='#2A1150';c.beginPath();c.moveTo(0,h);c.lineTo(180,190);c.lineTo(330,320);c.lineTo(520,120);c.lineTo(w,h);c.fill();c.fillStyle='#FFE8B8';c.beginPath();c.arc(600,120,62,0,7);c.fill();c.fillStyle='#fff';c.font='italic 900 92px Arial Black';c.fillText('CÓNDOR',44,128);c.fillText('VELOZ',44,226)});
  const lp=new T.Mesh(new T.PlaneGeometry(.84,.46),mat('lb','#fff',.4,{map:lb,coat:.5}));lp.rotation.x=Math.PI/2;lp.position.set(.22,.277,1.06);lp.receiveShadow=true;g.add(lp);
  for(let i=0;i<3;i++)cyl([-.95,-.35+i*.32,.38],.1,.06,i?cr:pk,.02,undefined,g);box([.22,-.845,.2],[1.5,.03,.05],mat('ld','#FF4FA0',.3,{emit:9}),.008,undefined,g);for(const x of[-.95,-.68])cyl([x,-.85,.2],.075,.05,dk,.015,[90,0,0],g);
  mando(g,[-.78,-1.42,.085],[0,0,14],sh,dk,[pk,mat('k2','#29D7E8',.25,{coat:.8,emit:.3})]);tube([[-.95,-.87,.2],[-.95,-1.0,.08],[-.9,-1.08,.04],[-.82,-1.18,.09]],.022,dk,g);return[g,1.35]}
export function disco(){const g=grp(),sh=mat('d1','#D9CDB8',.4,{coat:.3}),bk=mat('d3','#17171B',.35,{coat:.5}),or=mat('d5','#FF6A1F',.28,{coat:.7,emit:.35});
  poly([[-.95,.05],[.9,.05],[.9,.62],[.55,.66],[-.80,.40],[-.95,.30]],2.7,sh,[0,0,0],.05,g);box([0,-.02,.03],[2.5,1.6,.06],bk,.02,undefined,g);
  const t=grp([.42,-.08,.535],[10.9,0,0],g);cyl([0,0,.0],.72,.05,bk,.02,undefined,t,.72,120);
  const dt=tex(512,512,(c,w,h)=>{c.translate(w/2,h/2);for(let i=0;i<360;i++){c.rotate(Math.PI/180);c.fillStyle=`hsl(${(i*2)%360} 85% ${45+18*Math.sin(i*.12)}%)`;c.beginPath();c.moveTo(0,0);c.arc(0,0,250,0,.03);c.fill()}});
  cyl([0,0,.035],.6,.012,mat('d6','#fff',.12,{map:dt,metal:.65,coat:1}),.003,undefined,t,.6,120);cyl([0,0,.046],.2,.012,or,.004,undefined,t);cyl([0,0,.06],.06,.05,bk,.01,undefined,t);
  mesh2(new T.TorusGeometry(.70,.028,14,140),or,[0,0,.035],t);
  for(let i=0;i<3;i++)box([-.88,-.45+i*.34,.47+i*.066],[.5,.2,.07],i?bk:or,.03,[10.9,0,0],g);
  for(const x of[-.7,-.2])box([x,-.945,.19],[.34,.03,.1],bk,.02,undefined,g);box([.75,-.945,.19],[.7,.02,.03],mat('dg','#FFB35C',.3,{emit:12}),.006,undefined,g);
  mando(g,[-.82,-1.5,.085],[0,0,12],sh,bk,[or,bk],bk);tube([[-.7,-.96,.19],[-.7,-1.1,.07],[-.8,-1.15,.04],[-.82,-1.26,.09]],.022,bk,g);return[g,.75]}
export function torre(){const g=grp(),bk=mat('t1','#1A1F2A',.28,{coat:.8,metal:.35}),wh=mat('t2','#C9D3DE',.32,{coat:.6}),cy=mat('t3','#28D8FF',.3,{emit:12});
  poly([[-.62,.08],[.72,.08],[.92,2.45],[-.10,2.45],[-.42,2.15]],.34,bk,[0,0,0],.03,g);
  for(const s of[-1,1])poly([[-.70,.02],[.55,.02],[.66,1.25],[-.20,2.62],[-.44,2.62]],.09,wh,[s*.25,0,0],.03,g);
  const f=grp([0,-.60,1.12],[-5.7,0,0],g);box([0,0,0],[.05,.03,1.7],cy,.01,undefined,f);
  for(const s of[-1,1])poly([[-.42,.45],[.40,.45],[.44,.52],[-.41,.52]],.012,cy,[s*.30,0,0],0,g);box([0,.05,.04],[1.25,1.5,.08],bk,.035,undefined,g);
  mando(g,[-1.25,-.95,.085],[0,0,20],wh,bk,[cy,bk],bk);return[g,2.6]}
export function cubo(){const g=grp(),wh=mat('q1','#DDEFE6',.32,{coat:.6}),dk=mat('q2','#10211D',.35,{coat:.5}),gn=mat('q4','#19E8A2',.3,{emit:9}),gs=mat('q5','#12B981',.28,{coat:.8,emit:.3});
  const b=cyl([0,0,.52],1.05,.86,wh,.10,[0,0,0],g,.92,6);b.geometry.computeVertexNormals();b.material=mat('q1f','#DDEFE6',.32,{coat:.6,flat:true});
  cyl([0,0,.06],1.0,.1,dk,.02,undefined,g,1.0,6).material=mat('q2f','#10211D',.35,{flat:true});cyl([0,0,.97],.72,.05,dk,.015,undefined,g,.72,110);mesh2(new T.TorusGeometry(.72,.02,12,140),gn,[0,0,.985],g);sph([0,0,.95],.6,mat('q6','#0C3B2F',.08,{coat:1}),g,[1,1,.42]);sph([0,0,1.0],.26,gn,g,[1,1,.5]);
  for(let k=0;k<6;k++){const a=grp([0,0,0],[0,0,k*60],g);if(k===0||k===5){box([0,-.90,.42],[.62,.05,.09],dk,.02,[-6,0,0],a);cyl([-.18,-.925,.26],.05,.04,dk,.012,[90,0,0],a);cyl([.18,-.925,.26],.05,.04,dk,.012,[90,0,0],a)}}
  mando(g,[-1.05,-1.35,.085],[0,0,20],wh,dk,[gs,dk],dk);return[g,1.3]}
export const MAQ={arcade,cartucho,disco,torre,cubo};
