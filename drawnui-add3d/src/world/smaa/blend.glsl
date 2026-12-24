in vec2 uv;
out vec4 frag;
void main(){vec4 d; SMAANeighborhoodBlendingVS(uv,d); frag=SMAANeighborhoodBlendingPS(uv,d,SMAATexturePass2D(sourceTex),SMAATexturePass2D(tableA));}
