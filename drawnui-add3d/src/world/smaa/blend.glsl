in vec2 uv;out vec4 frag;uniform sampler2D sourceTex,tableA,tableB;
void main(){vec4 d; SMAANeighborhoodBlendingVS(uv,d); frag=SMAANeighborhoodBlendingPS(uv,d,sourceTex,tableA);}
