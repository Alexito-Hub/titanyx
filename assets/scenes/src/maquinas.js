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

export function buzon(){const g=grp(),cr=mat('bz1','#E9E2D2',.42,{coat:.25}),rd=mat('bz2','#C81E2E',.3,{coat:.7}),bk=mat('bz3','#1B1A1F',.42,{coat:.3});
  box([0,0,.42],[2.3,1.75,.62],cr,.09,undefined,g,6);box([0,.1,.80],[2.3,1.5,.2],bk,.06,undefined,g,5);box([-.35,-.5,.93],[1.35,.75,.1],rd,.05,[-9,0,0],g,5);for(let i=0;i<9;i++)box([-.35,.12+i*.07,.905],[1.35,.03,.02],cr,.006,undefined,g);
  for(let i=0;i<2;i++)cyl([.82,-.1+i*.42,.93],.13,.08,i?cr:rd,.03,undefined,g);box([0,-.88,.42],[1.5,.03,.05],mat('bz4','#FF5A4A',.3,{emit:10}),.008,undefined,g);for(const x of[-.92,.92])cyl([x,-.885,.42],.09,.05,bk,.02,[90,0,0],g);
  mando(g,[-.82,-1.5,.085],[0,0,12],cr,bk,[rd]);return[g,1.0]}
export function bolsillo(){const g=grp(),b=mat('gb1','#3346D8',.42,{coat:.25}),bk=mat('g2','#0C0D16',.2,{coat:1}),gr=mat('g3','#D9DEEE',.35,{coat:.5}),or=mat('g4','#FFB021',.25,{coat:.8,emit:.35});const p=grp([0,.05,1.05],[-68,0,0],g);
  const P=[];for(let i=0;i<120;i++){const t=i/120*Math.PI*2,c=Math.cos(t),s=Math.sin(t);P.push([1.55*Math.sign(c)*Math.pow(Math.abs(c),.42),.78*Math.sign(s)*Math.pow(Math.abs(s),.55)])}const G=new T.ExtrudeGeometry(new T.Shape(P.map(q=>new T.Vector2(...q))),{depth:.16,bevelEnabled:true,bevelSize:.09,bevelThickness:.09,bevelSegments:9,bevelOffset:-.08});G.translate(0,0,-.08);const m=new T.Mesh(G,b);m.castShadow=m.receiveShadow=true;const v=new T.Group();v.rotation.x=Math.PI;p.rotation.set(R(68),0,0);p.add(m);
  box([0,.05,.17],[1.62,1.1,.05],bk,.02,undefined,p);const sc=tex(960,640,(c,w,h)=>{const q=16;const F=(x,y,a,b,k)=>{c.fillStyle=k;c.fillRect(x*q,y*q,a*q,b*q)};F(0,0,60,40,'#5AC8FA');F(44,4,7,7,'#FFF3B0');[[2,24,14],[12,18,22],[30,22,18],[44,16,20]].forEach(([x,y,a],i)=>{for(let k=0;k<a/2;k++)F(x+k,y+k*0+Math.abs(a/4-k)*1.2|0,1.2,30,i%2?'#3A7D5A':'#2F6B86')});F(0,33,60,7,'#7A4A22');F(0,32,60,2,'#5BD16A');F(20,26,5,6,'#E5304A');F(21,23,3,3,'#FFD9A8');for(let i=0;i<4;i++)F(30+i*4,24,2,2,'#FFD23F')});
  const q=new T.Mesh(new T.PlaneGeometry(1.42,.93),mat('g5','#000',.1,{emit:1.5,ecol:'#fff',map:sc}));q.position.set(0,.05,.199);p.add(q);
  cyl([-1.16,.1,.18],.24,.05,bk,.02,undefined,p);for(const a of[0,90])box([-1.16,.1,.22],[.36,.12,.06],gr,.03,[0,0,a],p);cyl([1.04,-.02,.2],.14,.1,or,.04,undefined,p);cyl([1.31,.2,.2],.14,.1,or,.04,undefined,p);for(let i=0;i<5;i++)box([1.08+i*.07,-.42,.175],[.03,.22,.02],bk,.008,[0,0,-25],p);for(const s of[-1,1])box([s*1.05,.74,.02],[.62,.12,.14],gr,.05,undefined,p);
  box([0,.25,.35],[1.3,.5,.12],bk,.05,[25,0,0],g);box([0,.55,.06],[1.6,.9,.1],bk,.04,undefined,g);return[g,1.7]}
export function vela(){const g=grp(),wh=mat('w1','#EEF3F8',.26,{coat:.9}),gy=mat('w2','#8E9BAA',.4,{metal:.4}),bl=mat('w3','#48C8FF',.3,{emit:12}),dk=mat('w4','#1A222C',.4,{coat:.4});
  poly([[-.75,.22],[.75,.22],[.62,2.05],[-.40,2.05]],.52,wh,[0,0,0],.07,g);const f=grp([0,-.60,1.15],[-10.6,0,0],g);box([.06,0,0],[.06,.05,1.25],bl,.015,undefined,f);box([-.12,0,.35],[.05,.03,.12],dk,.01,undefined,f);box([0,0,.12],[1.15,1.35,.1],gy,.045,undefined,g);cyl([0,0,.05],.75,.08,dk,.03,undefined,g);
  const w=grp([-1.25,-.85,.12],[0,0,38],g);box([0,0,0],[.27,1.25,.2],wh,.07,undefined,w,6);cyl([0,.42,.1],.075,.05,dk,.02,undefined,w);for(const a of[0,90])box([0,.42,.13],[.15,.05,.03],gy,.01,[0,0,a],w);cyl([0,.12,.11],.08,.04,bl,.015,undefined,w);for(const y of[-.12,-.3])cyl([0,y,.11],.045,.04,gy,.014,undefined,w);
  const n=grp([-.62,-1.35,.13],[0,0,30],g);box([0,0,0],[.28,.72,.24],wh,.11,undefined,n,6);sph([0,.16,.18],.11,dk,n,[1,1,.6]);tube([[-1.55,-1.3,.12],[-1.3,-1.75,.03],[-.8,-1.85,.03],[-.45,-1.65,.12]],.018,wh,g);return[g,2.05]}
export function arco(){const g=grp(),bk=mat('a1','#0D0D13',.12,{coat:1}),cr=mat('a2','#C7CCD8',.16,{metal:1}),rd=mat('a3','#FF3B5C',.3,{emit:9}),dk=mat('a4','#1D1E27',.45);const P=[[-.95,.1]];for(let i=0;i<=24;i++){const t=Math.PI*(1-i/24);P.push([Math.cos(t)*.95,.62+Math.sin(t)*.42])}P.push([.95,.1]);
  const o=poly(P,2.7,bk,[0,0,0],.04,g);for(const s of[-1,1]){const c=poly(P.map(([y,z])=>[y*1.02,.02+z*1.01]),.05,cr,[s*1.36,0,0],.012,g)}box([.1,-.955,.42],[1.7,.03,.055],rd,.01,undefined,g);box([-.95,-.96,.42],[.22,.03,.1],dk,.02,undefined,g);box([0,0,.05],[2.5,1.6,.1],dk,.03,undefined,g);
  mando(g,[-.82,-1.52,.085],[0,0,12],bk,dk,[cr,rd],dk);return[g,1.05]}
export function corte(){const g=grp(),bk=mat('o1','#20242E',.34,{coat:.5}),gl=mat('o2','#0A0C12',.08,{coat:1}),bl=mat('o3','#5AA0FF',.3,{emit:12}),dk=mat('o4','#0F1117',.5);
  const s=[[-1.0,0],[.75,0],[1.0,.44],[-.75,.44]];const a=grp([0,0,.1],[0,0,0],g);poly(s,1.25,bk,[-.68,0,0],.015,a);poly(s,1.25,gl,[.62,0,0],.015,a);poly([[-.98,.03],[.75,.03],[.98,.41],[-.75,.41]],.045,bl,[-.03,0,0],0,a);box([-.03,-.02,.452],[.05,1.72,.012],bl,0,undefined,a);for(let i=0;i<3;i++)box([.62,-.93+i*.055,.15+i*.1],[1.1,.02,.02],dk,.004,undefined,a);box([0,0,.05],[2.2,1.3,.1],dk,.03,undefined,g);
  mando(g,[-.82,-1.52,.085],[0,0,12],bk,gl,[bl,dk],dk);return[g,.55]}
export const MAQ={arcade,cartucho,disco,torre,cubo,buzon,bolsillo,vela,arco,corte};
