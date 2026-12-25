import {T,setScene,mat,box,cyl,sph,poly,tube,grp,tex,area,glow,sky,render,R,mesh,letrero,plano,rnd,reseed} from './motor.js'; import {MAQ,mando} from './maquinas.js';
const rr=(a,b)=>a+(b-a)*rnd();
export default async function({fmt='pc',q=1,n=64,ids=false}){const sc=new T.Scene();setScene(sc);reseed(4);sc.background=new T.Color('#0A0714');
  const pis=tex(1024,1024,(c,w,h)=>{for(let i=0;i<10;i++){let y=-rnd()*400;while(y<h){const l=rr(260,460);c.fillStyle=`hsl(${rr(18,26)} ${rr(38,48)}% ${rr(20,29)}%)`;c.fillRect(i*w/10,y,w/10,l);for(let k=0;k<14;k++){c.fillStyle='rgba(20,8,4,.12)';c.fillRect(i*w/10+rnd()*w/10,y,2,l)}c.fillStyle='#140A08';c.fillRect(i*w/10,y,w/10,3);c.fillRect(i*w/10,y,3,l);y+=l}}});
  // suelo y dos paredes (corte de casa de muñecas)
  box([0,0,-.15],[8,8,.3],mat('losa','#241A38',.6),.04);const p=plano(7.7,7.7,mat('piso','#fff',.38,{map:pis,coat:.25}),[0,0,.004],[-90,0,0]);p.receiveShadow=true;
  const pa=mat('pared','#3A2A6B',.85),pb=mat('pared2','#2E2358',.85),bo=mat('borde','#1B1330',.6);box([0,4.0,2.3],[8.3,.3,4.9],pa,.03);
  // pared izquierda con ventana
  box([-4.0,-2.75,2.3],[.3,2.6,4.9],pb,.03);box([-4.0,2.75,2.3],[.3,2.8,4.9],pb,.03);box([-4.0,-.05,.6],[.3,2.9,1.5],pb,.02);box([-4.0,-.05,4.25],[.3,2.9,1.0],pb,.02);
  const ciu=tex(1024,900,(c,w,h)=>{const G=c.createLinearGradient(0,0,0,h);G.addColorStop(0,'#0B1240');G.addColorStop(.6,'#4A2A8A');G.addColorStop(1,'#E0567A');c.fillStyle=G;c.fillRect(0,0,w,h);c.fillStyle='#FFF1CF';c.beginPath();c.arc(w*.72,h*.22,56,0,7);c.fill();for(let i=0;i<13;i++){const x=i*82-20,b=rr(200,520);c.fillStyle='#0D0A24';c.fillRect(x,h-b,78,b);for(let a=0;a<4;a++)for(let j=0;j<b/34;j++)if(rnd()<.42){c.fillStyle=rnd()>.4?'#FFC86B':'#7AE1FF';c.fillRect(x+9+a*17,h-b+12+j*32,9,15)}}});
  plano(3.0,2.4,mat('ciudad','#000',.5,{emit:1.1,ecol:'#fff',map:ciu}),[-4.35,-.05,2.55],[0,0,90]);const ma=mat('marco','#EDE3D0',.5);for(const y of[-1.5,-.05,1.4])box([-3.95,y,2.55],[.34,.09,2.45],ma,.02);for(const z of[1.35,3.75])box([-3.93,-.05,z],[.42,3.0,.09],ma,.02);
  // tira de luz perimetral
  const lm=mat('led','#FF3D9A',.3,{emit:7}),lc=mat('led2','#22D3FF',.3,{emit:7});box([.1,3.80,4.55],[7.6,.05,.05],lm,.01);box([-3.80,0,4.55],[.05,7.6,.05],lc,.01);glow([[[-3.6,3.6,4.4],[3.8,3.6,4.4]]],'#FF3D9A',36,2,12);glow([[[-3.6,-3.6,4.4],[-3.6,3.6,4.4]]],'#22D3FF',30,2,12);
  // mueble y televisor
  const md=mat('madera','#6A3B22',.45,{coat:.4}),dk=mat('oscuro','#15131F',.4,{coat:.4});box([.0,3.25,.42],[3.6,.95,.12],md,.03);box([.0,3.25,.12],[3.6,.95,.1],md,.03);for(const x of[-1.76,.0,1.76])box([x,3.25,.27],[.08,.95,.4],md,.02);
  box([0,3.42,1.74],[2.9,.16,1.72],dk,.05);box([0,3.4,.68],[.9,.4,.45],dk,.05);
  const tv=tex(1280,720,(c,w,h)=>{});const im=new Image();im.src='/out/tele.jpg';await im.decode().catch(()=>{});const tt=im.width?tex(1280,720,(c,w,h)=>{const k=Math.max(w/im.width,h/im.height);c.drawImage(im,(w-im.width*k)/2,(h-im.height*k)/2,im.width*k,im.height*k)}):tv;
  plano(2.72,1.54,mat('pant','#000',.12,{emit:1.7,ecol:'#fff',map:tt,coat:1}),[0,3.33,1.74]);area([0,3.1,1.74],[0,-1.5,.2],'#FF9A6A',230,[2.6,1.4],{ang:72});
  const [co]=MAQ.disco();co.scale.setScalar(.36);co.position.set(-.85,3.1,.48);co.children.slice(-2).forEach(o=>co.remove(o));for(const s of[-1,1]){box([s*1.72,3.4,.62],[.44,.42,1.22],dk,.05);for(const z of[.38,.86])cyl([s*1.72,3.18,z],.14,.03,mat('cono','#FF6A1F',.4),.01,[90,0,0])}
  // estantería de juegos
  const X=2.98;box([X,3.72,1.85],[1.62,.1,3.7],md,.03);for(const x of[X-.78,X+.78])box([x,3.42,1.85],[.09,.66,3.7],md,.02);for(let k=0;k<5;k++)box([X,3.42,.08+k*.88],[1.56,.64,.08],md,.02);
  const cs=['#E5172F','#FF7A1E','#FFC21A','#12B981','#19A5E8','#5B43D8','#E0246A','#EDE3D0'];for(let k=0;k<4;k++){let x=X-.70;while(x<X+.60){const w=rr(.07,.13),h=rr(.5,.70);if(rnd()<.06){x+=.16;continue}const c=cs[Math.floor(rnd()*8)];box([x+w/2,3.34,.12+k*.88+h/2],[w-.008,.5,h],mat('lomo'+c,c,.4,{coat:.4}),.008);x+=w}}
  area([X,1.2,4.4],[X,3.4,1.6],'#FFD6A0',60,[1,.4],{ang:40});
  // recreativa, cama, puf, alfombra
  const [ar]=MAQ.arcade();ar.position.set(-3.0,2.85,0);ar.rotation.z=R(28);ar.scale.setScalar(1.02);
  const te=mat('tela','#1B9AAA',.9),t2=mat('tela2','#FFC857',.9),bl=mat('sab','#E9E1F5',.85);box([-2.75,-2.35,.22],[1.95,3.0,.34],md,.05);box([-2.75,-2.35,.52],[1.85,2.9,.34],bl,.13,undefined,undefined,6);box([-2.75,-2.78,.60],[1.95,2.05,.34],te,.15,undefined,undefined,6);box([-2.75,-1.72,.74],[1.96,.36,.12],t2,.05);box([-2.75,-1.18,.80],[1.2,.52,.26],mat('alm','#FF6F91',.9),.12,[-12,0,0],undefined,6);
  cyl([.55,.15,.02],2.05,.05,mat('alf','#5B2A9A',.95),.02);cyl([.55,.15,.035],1.72,.05,mat('alf2','#E0567A',.95),.02);cyl([.55,.15,.05],1.30,.05,mat('alf3','#FFB45A',.95),.02);
  const pf=mat('puf','#FF5A2A',.8);{const V=[[0,0],[.62,.0],[.86,.10],[.94,.30],[.86,.55],[.66,.80],[.44,1.02],[.24,1.16],[.10,1.24],[0,1.26]].map(p=>new T.Vector2(...p)),g=new T.LatheGeometry(new T.SplineCurve(V).getPoints(50),60);g.rotateX(Math.PI/2);const p=g.attributes.position;for(let i=0;i<p.count;i++){const z=p.getZ(i),k=z/1.26;p.setX(i,p.getX(i)+k*k*.42);p.setY(i,p.getY(i)-k*k*.30);if(z>.25){const d=Math.hypot(p.getX(i)+.25,p.getY(i)-.25);p.setZ(i,z-.42*Math.exp(-d*d/.28))}}g.computeVertexNormals();mesh(g,pf,[1.62,-.75,.05])}
  const m=mando(sc,[-.15,-.35,.17],[0,0,-28],mat('mb','#F1EADC',.35,{coat:.6}),dk,[mat('m1','#FF6A1F',.3,{emit:.4}),mat('m2','#19A5E8',.3,{emit:.4})],dk);m.scale.setScalar(.95);tube([[-.05,-.08,.12],[.05,.5,.09],[-.3,1.3,.08],[-.6,2.2,.03],[-.85,2.72,.3]],.022,dk);
  // cuadros y lámpara
  const cu=(t,a,b,x,z,w,h,r)=>{box([x,3.82,z],[w+.1,.05,h+.1],dk,.02,[0,r,0]);plano(w,h,mat('cu'+t,'#fff',.6,{map:tex(512,Math.round(512*h/w),(c,W,H)=>{const G=c.createLinearGradient(0,0,0,H);G.addColorStop(0,a);G.addColorStop(1,b);c.fillStyle=G;c.fillRect(0,0,W,H);c.fillStyle='rgba(255,240,210,.95)';c.beginPath();c.arc(W*.5,H*.42,W*.26,0,7);c.fill();c.fillStyle=b;c.beginPath();c.moveTo(0,H);c.lineTo(W*.32,H*.44);c.lineTo(W*.52,H*.68);c.lineTo(W*.74,H*.36);c.lineTo(W,H*.8);c.lineTo(W,H);c.fill();c.fillStyle='#FFF3D6';c.font='900 74px Arial Black';c.textAlign='center';c.fillText(t,W/2,H*.93)})}),[x,3.78,z],[0,r,0])};cu('SELVA','#12B981','#0B3B3A',-1.7,3.35,.95,1.25,0);cu('CÓNDOR','#FF8A3D','#4A1E6A',.1,3.5,1.5,.95,0);
  cyl([-3.3,-.45,.36],.32,.7,md,.03);cyl([-3.3,-.45,.86],.03,.4,dk,0);cyl([-3.3,-.45,1.2],.30,.36,mat('pant2','#FFD08A',.7,{emit:2.6}),.02,undefined,undefined,.20);point0(sc,[-3.1,-.45,1.15]);
  const ho=mat('plv','#2E9A56',.6,{two:true});cyl([3.25,-3.2,.3],.3,.6,mat('mac','#E8D9C0',.7),.03,undefined,undefined,.36);for(let i=0;i<13;i++){const g=new T.PlaneGeometry(.3,1.35,3,10);g.translate(0,.67,0);const p=g.attributes.position;for(let k=0;k<p.count;k++){const t=p.getY(k)/1.35;p.setX(k,p.getX(k)*Math.sin(Math.PI*Math.min(.97,t+.06)));p.setZ(k,-t*t*.55)}g.computeVertexNormals();mesh(g,ho,[3.25,-3.2,.55],[rr(48,78),0,i*28])}
  sky('#8A78FF',.10,9,[0,0,1]);area([5.5,-6.5,8.5],[0,.4,.8],'#FFD9BC',300,[3,3],{ang:44});area([-7.5,.2,4.6],[.5,-.2,0],'#6E8CFF',260,[1,1],{ang:26});
  // Mapa de objetos: cada uno de un gris (25·n), con lo que lo tapa delante.
  if(ids){sc.updateMatrixWorld(true);const en=(o,g)=>{for(;o;o=o.parent)if(o===g)return true;return false},B=new T.Box3(),V=new T.Vector3();sc.background=new T.Color(0,0,0);sc.fog=null;
    sc.traverse(o=>{if(!o.isMesh)return;B.setFromObject(o).getCenter(V);const{x,y,z}=V;let id=0;
      if(en(o,co))id=6;else if(en(o,ar))id=4;else if(en(o,m))id=7;else if(y>3.2&&Math.abs(x)<.2&&z>1.5&&z<2)id=1;else if(y>3.7&&z>2.7&&z<4&&Math.abs(x)<2.2&&B.max.x-B.min.x<3)id=2;else if(x>2&&y>3&&z<3.8&&B.max.x-B.min.x<2)id=3;else if(Math.hypot(x+3.3,y+.45)<.1)id=5;else if(x<-1.7&&y<-.8&&z<1.2&&B.max.z<1.3&&B.max.x-B.min.x<2.4)id=8;
      const mt=new T.MeshBasicMaterial({side:2,toneMapped:false,fog:false});mt.color.setRGB(id*25/255,id*25/255,id*25/255);o.material=mt})}
  const W=Math.round((fmt==='pc'?2000:900)*q),H=Math.round((fmt==='pc'?1000:1948)*q),c=fmt==='pc'?{cam:[11.35,-16.55,12.806],to:[-1.65,-1.55,1.956],ortho:10.9}:{cam:[13,-15,12.2],to:[0,0,.55],ortho:23.6};
  await render({W,H,...c,n,env:{at:[.4,-.6,1.8],hide:[],k:.55}})}
function point0(sc,p){const l=new T.PointLight('#FFC27A',9,6,2);l.position.set(...p);sc.add(l)}
