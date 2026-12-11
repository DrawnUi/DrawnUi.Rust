//! The GPU resource cache budget (DrawnUI `Super.GpuResourceCacheBytes`): by default 12 screens of
//! 4-byte pixels; 0 leaves Skia's own default; a positive value is taken as it is. One test: the
//! setting is process-wide.

#[test]
fn the_budget_is_twelve_screens_by_default_and_follows_the_setting() {
    assert_eq!(drawnui::gpu_resource_cache_bytes(), -1, "auto by default");
    // A 1080 x 2400 phone: 1080 * 2400 * 4 * 12 bytes, about 119 MB.
    assert_eq!(drawnui::resolve_gpu_resource_cache_bytes(1080 * 2400), 1080 * 2400 * 48);
    // A screen not known yet: Skia keeps its default.
    assert_eq!(drawnui::resolve_gpu_resource_cache_bytes(0), 0);
    drawnui::set_gpu_resource_cache_bytes(0);
    assert_eq!(drawnui::resolve_gpu_resource_cache_bytes(1080 * 2400), 0, "0: Skia's default");
    drawnui::set_gpu_resource_cache_bytes(64 << 20);
    assert_eq!(drawnui::resolve_gpu_resource_cache_bytes(1080 * 2400), 64 << 20);
    drawnui::set_gpu_resource_cache_bytes(-5);
    assert_eq!(drawnui::gpu_resource_cache_bytes(), -1, "below -1 is auto");
    // The automatic budget is native's: the browser keeps Skia's own default.
    assert_eq!((drawnui::auto_budget_screens(false), drawnui::auto_budget_screens(true)), (12, 0));
}
