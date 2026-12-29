in vec2 uv;
out vec4 frag;
void main(){vec4 d[3]; SMAAEdgeDetectionVS(uv,d); frag=vec4(SMAALumaEdgeDetectionPS(uv,d,SMAATexturePass2D(sourceTex),SMAATexturePass2D(tableA)),0.,1.);}
