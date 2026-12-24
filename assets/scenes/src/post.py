# Revelado: brillo de los neones, curva de cine y viñeta.
import sys,json,numpy as np
from PIL import Image,ImageFilter
def blur(a,r):
    h,w=a.shape[:2]; k=max(1,int(r/3)); s=[np.asarray(Image.fromarray(a[...,c].astype('f4'),mode='F').resize((max(2,w//k),max(2,h//k)),Image.BOX).filter(ImageFilter.GaussianBlur(0)) if False else Image.fromarray(a[...,c].astype('f4'),mode='F').resize((max(2,w//k),max(2,h//k)),Image.BOX)) for c in range(3)]
    out=[]
    x=np.arange(-9,10); g=np.exp(-(x/3.2)**2/2); g/=g.sum()
    for p in s:
        p=np.apply_along_axis(lambda v:np.convolve(np.pad(v,9,'edge'),g,'valid'),0,p); p=np.apply_along_axis(lambda v:np.convolve(np.pad(v,9,'edge'),g,'valid'),1,p); out.append(np.asarray(Image.fromarray(p.astype('f4'),mode='F').resize((w,h),Image.BICUBIC)))
    return np.stack(out,-1)
def film(x):
    x=np.maximum(x,0); m=np.array([[.842,.0784,.0792],[.0423,.8786,.0792],[.0424,.0784,.8791]]); y=x@m.T; y=np.clip((np.log2(np.maximum(y,1e-7))+12.47393)/16.5,0,1)
    y=15.5*y**6-40.14*y**5+31.96*y**4-6.868*y**3+.4298*y**2+.1191*y-.00232; y=np.maximum(y,0)**1.18; l=(y@np.array([.2126,.7152,.0722]))[...,None]; y=l+(y-l)*1.32
    mi=np.array([[1.1968,-.0980,-.0990],[-.0528,1.1519,-.0989],[-.0529,-.0980,1.1511]]); return np.clip(y@mi.T,0,1)
for a in sys.argv[1:]:
    n,*o=a.split(':'); ex=float(o[0]) if o else 1.; bl=float(o[1]) if len(o)>1 else .16
    d=json.load(open(f'out/{n}.json')); x=np.fromfile(f'out/{n}.f32','f4').reshape(d['h'],d['w'],4)[::-1,:,:3].copy(); x*=ex; u=d['h']/1000 if d['w']>d['h'] else d['w']/900
    hot=np.minimum(np.maximum(x-.9,0),12); x=x+bl*(blur(hot,6*u)*.55+blur(hot,22*u)*.35+blur(hot,70*u)*.30)
    yy,xx=np.mgrid[-1:1:d['h']*1j,-1:1:d['w']*1j]; x*=(1-.30*np.clip((xx**2*.8+yy**2*.7),0,1.4)**1.5)[...,None]
    y=film(x); y+=np.random.default_rng(1).normal(0,.006,y.shape[:2])[...,None]; Image.fromarray((np.clip(y,0,1)*255+.5).astype('u1')).save(f'out/{n}.png'); print(n,d,'media %.3f'%y.mean())
