#define WORLD_ENVIRONMENT
uniform vec4 zoneCenter,zoneExtent,zoneGround,zoneSky;
uniform vec4 strip0Center,strip0U,strip0V,strip0Color;
uniform vec4 strip1Center,strip1U,strip1V,strip1Color;
//!include world/reflection.sksl
#define float3 vec3
#define float4 vec4
//!include world/environment.sksl
#undef float4
#undef float3
