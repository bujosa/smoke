
// A group owns its timer and abort signal. Wait for every started operation,
// even after a winner or failure. Never replay a callback or abandon a write.
__ae_taskContext = new AsyncLocalStorage();

async function __ae_parallel(mode, input, limit, timeout, apply) {
  if (!Number.isSafeInteger(timeout) || timeout < 1 || timeout > 2147483647) {
    return err("Invalid task timeout");
  }
  if (!Number.isSafeInteger(limit) || limit < 1 || limit > 32) {
    return err("Invalid task limit");
  }
  if (!Array.isArray(input)) return err("Expected a task list");
  const parent = __ae_taskContext.getStore();
  if (parent?.aborted) return err("Task cancelled");
  const controller = new AbortController();
  const signal = controller.signal;
  const deadline = globalThis.performance.now() + timeout;
  const items = apply ? input.slice() : input;
  const values = new Array(items.length);
  let cursor = 0, outcome, panic;
  const finish = result => {
    if (!signal.aborted) {
      outcome = result;
      controller.abort();
    }
  };
  const stop = () => finish(err("Task cancelled"));
  const expire = () => finish(err("Task timed out"));
  parent?.addEventListener("abort", stop, {once:true});
  const timer = setTimeout(expire, timeout);

  async function worker() {
    let turns = 0;
    while (!signal.aborted && cursor < items.length) {
      // Also respect the deadline for already-resolved results. Periodically
      // let timers, cancellation in outer groups and unrelated requests run.
      if (++turns % 256 === 0) await new Promise(resolve => setTimeout(resolve, 0));
      if (signal.aborted || cursor >= items.length) return;
      if (globalThis.performance.now() >= deadline) return expire();
      const index = cursor++;
      let result;
      try {
        result = apply ? await apply(items[index]) : await items[index]();
      } catch (e) {
        // Never reject Promise.all before every sibling has drained.
        if (e instanceof __ae$Panic) {
          panic ??= e;
          stop();
          return;
        }
        result = e?.__aeBail === true ? e.v : err(__ae_errmsg(e));
      }
      if (signal.aborted) return;
      if (globalThis.performance.now() >= deadline) return expire();
      // A plain value is a success. A task that returns nothing reports true.
      if (!__ae_is_ok(result) && !__ae_is_err(result)) result = ok(result === undefined ? true : result);
      else if (__ae_is_err(result) && typeof result.error !== "string") {
        return finish(err("A parallel task error must be a String"));
      }
      if (mode === "race" || (mode === "any" && __ae_is_ok(result))) return finish(result);
      if (mode === "settle" || mode === "any") values[index] = result;
      else if (__ae_is_err(result)) return finish(result);
      else values[index] = result.value;
    }
  }

  try {
    await __ae_taskContext.run(signal, () =>
      Promise.all(Array.from({length:Math.min(items.length, limit)}, worker)));
    if (panic) throw panic;
    // If every candidate failed, report the first error in input order.
    return outcome ?? (mode === "any" ? values[0] : ok(values));
  } finally {
    clearTimeout(timer);
    parent?.removeEventListener("abort", stop);
  }
}
