# fade.py <video>: per frame, how opaque the pill and the circle are (0 = gone, 1 = full)
import sys, subprocess, io
from PIL import Image
v=sys.argv[1]
raw=subprocess.run(["ffmpeg","-loglevel","error","-i",v,"-f","rawvideo","-pix_fmt","rgb24","-"],capture_output=True).stdout
W,H=420,104; n=len(raw)//(W*H*3)
def lum(img,box):
    x0,y0,x1,y1=box; s=0;c=0
    for y in range(y0,y1):
        for x in range(x0,x1):
            r,g,b=img.getpixel((x,y)); s+=r+g+b; c+=1
    return s/c
frames=[Image.frombytes("RGB",(W,H),raw[i*W*H*3:(i+1)*W*H*3]) for i in range(n)]
PILL=(40,22,80,34); CIRC=(318,30,326,38)   # dark areas away from bars/icon
bgP=lum(frames[-1],PILL); bgC=lum(frames[-1],CIRC)
fP=lum(frames[0],PILL); fC=lum(frames[0],CIRC)
rows=[]
for i,f in enumerate(frames):
    p=(bgP-lum(f,PILL))/max(bgP-fP,1); c=(bgC-lum(f,CIRC))/max(bgC-fC,1)
    rows.append((i,max(0,min(1,p)),max(0,min(1,c))))
def first_below(k,th=0.05):
    for r in rows:
        if r[k]<th: return r[0]
    return None
fade_p=next((r[0] for r in rows if r[1]<0.95),None); fade_c=next((r[0] for r in rows if r[2]<0.95),None)
gp=first_below(1); gc=first_below(2)
ms=lambda f: None if f is None else round(f*1000/30)
print(f"{v.split('/')[-1]}: frames={n} pill fade starts {ms(fade_p)} ms gone {ms(gp)} ms | circle fade starts {ms(fade_c)} ms gone {ms(gc)} ms | gap gone {None if gp is None or gc is None else ms(gc)-ms(gp)} ms")
if len(sys.argv)>2:
    for r in rows: print(f"{round(r[0]*1000/30):5d} ms pill={r[1]:.2f} circle={r[2]:.2f}")
