// The host of a plugin, as small as a test needs it: Copilot's own runs in a Web Worker and asks
// the app for the network, storage and secrets.

const encoder = new TextEncoder();
const decoder = new TextDecoder();

/** Starts a module. `answer` handles its requests; `send` gets its MCP messages. */
export async function start(bytes, answer, send, privateAction = false) {
  let next = 0;
  const read = (pointer, length) =>
    decoder.decode(new Uint8Array(instance.exports.memory.buffer, pointer, length));
  const write = (text) => {
    const data = encoder.encode(text);
    const pointer = instance.exports.copilot_allocate(data.length);
    new Uint8Array(instance.exports.memory.buffer, pointer, data.length).set(data);
    return [pointer, data.length];
  };
  const copilot = {
    send: (pointer, length) => send(JSON.parse(read(pointer, length))),
    request: (pointer, length) => {
      const id = next++;
      Promise.resolve(JSON.parse(read(pointer, length)))
        .then(answer)
        .then(
          (value) => ({ value: value ?? null }),
          (error) => ({ error: error.message })
        )
        .then((reply) => instance.exports.copilot_answer(id, ...write(JSON.stringify(reply))));
      return id;
    },
    now: () => Date.now(),
    random: (pointer, length) =>
      crypto.getRandomValues(new Uint8Array(instance.exports.memory.buffer, pointer, length)),
  };
  const { instance } = await WebAssembly.instantiate(bytes, { copilot });
  if (privateAction) return instance.exports.copilot_sign_in();
  return (message) => instance.exports.copilot_receive(...write(JSON.stringify(message)));
}
