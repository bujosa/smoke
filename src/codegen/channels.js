
// Every lexical block with a spawn owns its unfinished children. A cancellation
// requests cooperative shutdown. join() always waits for the callback to exit.
function __ae$scope() { return {children: new Set(), panic: null}; }
function __ae$spawn(scope, run) {
  const children = scope.children;
  const parent = __ae_taskContext.getStore();
  if (parent?.aborted || children.size >= 32) {
    const reason = parent?.aborted ? "Task cancelled" : "Task limit exceeded";
    return {cancel: () => false, join: () => Promise.resolve(err(reason))};
  }
  const controller = new AbortController();
  const signal = controller.signal;
  let done = false;
  const cancel = () => {
    if (done || signal.aborted) return false;
    controller.abort();
    return true;
  };
  let panic;
  const handle = { cancel, async join() {
    const value = await result;
    if (panic) throw panic;
    return value;
  } };
  children.add(handle);
  parent?.addEventListener("abort", cancel, { once: true });
  const result = __ae_taskContext.run(signal, async () => {
    try {
      const value = await run();
      if (signal.aborted) return err("Task cancelled");
      // A plain value is a success. A routine that returns nothing reports true.
      if (!__ae_is_ok(value) && !__ae_is_err(value)) return ok(value === undefined ? true : value);
      return __ae_is_ok(value) || typeof value.error === "string"
        ? value : err("A routine error must be a String");
    } catch (e) {
      if (e instanceof __ae$Panic) {
        // Retain an unjoined failure without creating an unhandled rejection.
        panic = e;
        scope.panic ??= e;
        return;
      }
      if (signal.aborted) return err("Task cancelled");
      return e?.__aeBail === true ? e.v : err(__ae_errmsg(e));
    } finally {
      done = true;
      children.delete(handle);
      parent?.removeEventListener("abort", cancel);
    }
  });
  return handle;
}

async function __ae$drain(scope) {
  const active = Array.from(scope.children);
  for (const child of active) child.cancel();
  await Promise.allSettled(active.map(child => child.join()));
  if (scope.panic) throw scope.panic;
}

// Register one waiter on one or many channels. Removing every registration
// synchronously on the winning operation prevents a second message being lost.
function __ae$channelWait(timeout, signal, register) {
  return new Promise(resolve => {
    const cancel = () => finish(err("Task cancelled"));
    const timer = setTimeout(() => finish(err("Channel timed out")), timeout);
    signal?.addEventListener("abort", cancel, {once:true});
    const cleanup = register(finish);
    function finish(value) {
      cleanup();
      clearTimeout(timer);
      signal?.removeEventListener("abort", cancel);
      resolve(value);
    }
  });
}

function __ae$channelError(timeout, signal) {
  if (signal?.aborted) return err("Task cancelled");
  if (!Number.isSafeInteger(timeout) || timeout < 1 || timeout > 2147483647) {
    return err("Invalid channel timeout");
  }
}

const __ae$channels = new WeakMap();
function __ae$channel(capacity) {
  const valid = Number.isSafeInteger(capacity) && capacity >= 0 && capacity <= 65536;
  const writers = new Set(), readers = new Set();
  const buffer = [];
  let head = 0, count = 0, closed = false, transfers = 0;

  // A hot producer and consumer can keep resolving each other in microtasks
  // forever. Let timers, HTTP requests and outer cancellation make progress.
  function ready(value) {
    if (++transfers % 512 !== 0) return value;
    return new Promise(resolve => setTimeout(resolve, 0, value));
  }

  // Capacity zero is a rendezvous: a writer waits for a reader.
  function put(value) {
    buffer[(head + count) % capacity] = value;
    count++;
  }
  function take() {
    const writer = writers.values().next().value;
    if (count > 0) {
      const value = buffer[head];
      buffer[head] = undefined;
      head = (head + 1) % capacity;
      count--;
      if (writer) {
        put(writer.value);
        writer.finish(ok(true));
      }
      return ready(ok(value));
    }
    if (writer) {
      writer.finish(ok(true));
      return ready(ok(writer.value));
    }
  }

  const channel = {
    send(value, timeout = 30000) {
      const signal = __ae_taskContext.getStore();
      const failure = __ae$channelError(timeout, signal);
      if (failure) return failure;
      if (!valid) return err("Invalid channel capacity");
      if (closed) return err("Channel closed");
      const reader = readers.values().next().value;
      if (reader) {
        reader.finish(ok(value));
        return ready(ok(true));
      }
      if (count < capacity) {
        put(value);
        return ready(ok(true));
      }
      return __ae$channelWait(timeout, signal, finish => {
        const writer = {value, finish};
        writers.add(writer);
        return () => writers.delete(writer);
      });
    },
    receive(timeout = 30000) {
      const signal = __ae_taskContext.getStore();
      const failure = __ae$channelError(timeout, signal);
      if (failure) return failure;
      if (!valid) return err("Invalid channel capacity");
      const value = take();
      if (value) return value;
      if (closed) return err("Channel closed");
      return __ae$channelWait(timeout, signal, finish => {
        const reader = {finish, closed: () => finish(err("Channel closed"))};
        readers.add(reader);
        return () => readers.delete(reader);
      });
    },
    close() {
      if (closed) return false;
      closed = true;
      for (const writer of writers) writer.finish(err("Channel closed"));
      for (const reader of readers) {
        readers.delete(reader);
        reader.closed();
      }
      return true;
    }
  };
  __ae$channels.set(channel, {valid, take, readers, closed: () => closed});
  return channel;
}

function __ae$select(input, timeout) {
  const signal = __ae_taskContext.getStore();
  const failure = __ae$channelError(timeout, signal);
  if (failure) return failure;
  if (!Array.isArray(input) || input.length === 0 || input.length > 32) {
    return err("Invalid channel list");
  }
  const channels = Array.from(new Set(input), value => __ae$channels.get(value));
  if (channels.some(channel => !channel)) return err("Invalid channel list");
  if (channels.some(channel => !channel.valid)) return err("Invalid channel capacity");
  // Already-ready channels use list order. Closed buffers drain before EOF.
  for (const channel of channels) {
    const item = channel.take();
    if (item) return item;
  }
  const open = channels.filter(channel => !channel.closed());
  if (!open.length) return err("Channel closed");
  return __ae$channelWait(timeout, signal, finish => {
    let remaining = open.length;
    const reader = {finish, closed() {
      if (--remaining === 0) finish(err("Channel closed"));
    }};
    for (const channel of open) channel.readers.add(reader);
    return () => { for (const channel of open) channel.readers.delete(reader); };
  });
}
