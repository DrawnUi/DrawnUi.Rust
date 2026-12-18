uniform float sunPower;
in vec3 P;
uniform vec3 eye,sun;
out vec4 outputColor;
vec3 skyRadiance(vec3 v){return coastSky(v,sun,sunPower);}
