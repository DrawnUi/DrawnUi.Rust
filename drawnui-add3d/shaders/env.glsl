
vec3 dui_env_dir(vec3 d) { return vec3(u_env_look.y * d.x - u_env_look.z * d.z, d.y, u_env_look.z * d.x + u_env_look.y * d.z); }
vec2 dui_env_uv(vec3 d) { return vec2(atan(d.z, d.x) * 0.15915494 + 0.5, acos(clamp(d.y, -1.0, 1.0)) * 0.31830989); }