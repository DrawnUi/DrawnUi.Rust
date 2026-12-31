// JavaScript the browser build calls on emscripten's OpenAL Web Audio context, compiled into the
// emscripten glue (EM_JS) instead of being evaluated from strings: pages whose Content Security
// Policy forbids eval play sound as well. Each EM_JS function is reached through a plain C
// function the Rust code calls, so the object is linked from a static archive too.
#include <emscripten/em_js.h>

// The context runs.
EM_JS(int, dui_js_audio_running, (void), {
  var c = AL.currentCtx && AL.currentCtx.audioCtx;
  return c && c.state === 'running' ? 1 : 0;
});

// Its context resumed without a gesture: Safari allows it once an interruption ended.
EM_JS(void, dui_js_audio_resume, (void), {
  var c = AL.currentCtx && AL.currentCtx.audioCtx;
  if (c && c.state !== 'running' && c.state !== 'closed') c.resume().catch(() => {});
});

// Inside a user gesture: its context resumed and a one-sample silent buffer started on it. iOS
// Safari keeps a context's output muted, even while it reports "running", until a sound is
// started inside a gesture; the output's own buffers start later, on the pump's timer.
EM_JS(void, dui_js_audio_unlock, (void), {
  var c = AL.currentCtx && AL.currentCtx.audioCtx;
  if (!c || c.state === 'closed') return;
  if (c.state !== 'running') c.resume().catch(() => {});
  var s = c.createBufferSource();
  s.buffer = c.createBuffer(1, 1, c.sampleRate);
  s.connect(c.destination);
  s.start(0);
});

// Its context closed: emscripten's alcDestroyContext leaves it open, and iOS allows a page only
// a few.
EM_JS(void, dui_js_audio_close, (void), {
  var c = AL.currentCtx && AL.currentCtx.audioCtx;
  if (c && c.state !== 'closed') c.close().catch(() => {});
});

// emscripten's OpenAL queues this far ahead (seconds).
EM_JS(void, dui_js_audio_lookahead, (double seconds), {
  AL.QUEUE_LOOKAHEAD = seconds;
});

int dui_audio_running(void) { return dui_js_audio_running(); }
void dui_audio_resume(void) { dui_js_audio_resume(); }
void dui_audio_unlock(void) { dui_js_audio_unlock(); }
void dui_audio_close(void) { dui_js_audio_close(); }
void dui_audio_lookahead(double seconds) { dui_js_audio_lookahead(seconds); }
