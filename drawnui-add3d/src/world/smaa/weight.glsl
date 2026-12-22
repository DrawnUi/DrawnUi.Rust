in vec2 uv;out vec4 frag;uniform sampler2D sourceTex,tableA,tableB;
void main(){vec4 d[3]; vec2 px; SMAABlendingWeightCalculationVS(uv,px,d); frag=SMAABlendingWeightCalculationPS(uv,px,d,sourceTex,tableA,tableB,vec4(0.));}
