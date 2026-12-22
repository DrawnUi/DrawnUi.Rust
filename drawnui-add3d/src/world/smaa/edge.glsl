in vec2 uv;out vec4 frag;uniform sampler2D sourceTex,tableA,tableB;
void main(){vec4 d[3]; SMAAEdgeDetectionVS(uv,d); frag=vec4(SMAALumaEdgeDetectionPS(uv,d,sourceTex),0.,1.);}
