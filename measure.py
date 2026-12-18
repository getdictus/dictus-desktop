import sys
from PIL import Image
im=Image.open(sys.argv[1]).convert('RGB')
W,H=im.size
def dark(p): return sum(p)<90
# circle region x>=305
cols=[x for x in range(305,415) if any(dark(im.getpixel((x,y))) for y in range(10,H))]
rows=[y for y in range(10,H) if any(dark(im.getpixel((x,y))) for x in range(305,415))]
pill_rows=[y for y in range(10,H) if any(dark(im.getpixel((x,y))) for x in range(100,200))]
cw=cols[-1]-cols[0]+1; ch=rows[-1]-rows[0]+1
# flat edge: width of the dark run on the topmost row of the circle
top=[x for x in range(305,415) if dark(im.getpixel((x,rows[0])))]
print(f"{sys.argv[1].split('/')[-1]}: circle {cw}x{ch} (x {cols[0]}-{cols[-1]}, y {rows[0]}-{rows[-1]}), top-row run {len(top)}px, pill height {pill_rows[-1]-pill_rows[0]+1}")
