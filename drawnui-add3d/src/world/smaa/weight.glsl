in vec2 uv;
out vec4 frag;
void main(){vec4 d[3]; vec2 px; SMAABlendingWeightCalculationVS(uv,px,d); frag=SMAABlendingWeightCalculationPS(uv,px,d,SMAATexturePass2D(sourceTex),SMAATexturePass2D(tableA),SMAATexturePass2D(tableB),vec4(0.));}
