# sheet.py <before.mp4> <after.mp4> <out.png> <start_ms> <end_ms> <step_ms> <title>
import sys, subprocess
from PIL import Image, ImageDraw, ImageFont
b,a,out,t0,t1,st,title=sys.argv[1:8]; t0,t1,st=int(t0),int(t1),int(st)
W,H=420,104
def frames(v):
    raw=subprocess.run(["ffmpeg","-loglevel","error","-i",v,"-f","rawvideo","-pix_fmt","rgb24","-"],capture_output=True).stdout
    return [Image.frombytes("RGB",(W,H),raw[i*W*H*3:(i+1)*W*H*3]) for i in range(len(raw)//(W*H*3))]
fb,fa=frames(b),frames(a)
times=list(range(t0,t1+1,st))
font=ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",14)
LW=90; top=40
sheet=Image.new("RGB",(LW+2*W+10,top+len(times)*(H+4)),"white")
d=ImageDraw.Draw(sheet)
d.text((6,6),title,fill="black",font=font)
d.text((LW,22),"before (main 8fa9515)",fill="black",font=font); d.text((LW+W+10,22),"after (4682612)",fill="black",font=font)
for r,t in enumerate(times):
    i=round(t*30/1000); y=top+r*(H+4)
    d.text((6,y+H//2-8),f"{t-t0:+d} ms",fill="black",font=font)
    if i<len(fb): sheet.paste(fb[i],(LW,y))
    if i<len(fa): sheet.paste(fa[i],(LW+W+10,y))
sheet.save(out)
print(out, sheet.size)
