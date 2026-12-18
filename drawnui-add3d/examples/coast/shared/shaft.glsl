in vec3 P;
in vec4 C,D;
uniform vec3 eye;
uniform float beamCount;
out vec4 outputColor;
void main(){outputColor=coastShaft(P,C,D,eye,beamCount);}
