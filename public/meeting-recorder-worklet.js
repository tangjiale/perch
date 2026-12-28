class MeetingRecorderProcessor extends AudioWorkletProcessor {
  constructor(options) {
    super();
    const target = options?.processorOptions?.batchSamples;
    this.batchSamples = Number.isInteger(target) && target >= 128 ? target : 1024;
    this.buffer = new Float32Array(this.batchSamples);
    this.offset = 0;
    this.stopped = false;
    this.port.onmessage = (event) => {
      if (event.data === "stop") {
        this.flush();
        this.stopped = true;
      }
    };
  }

  flush() {
    if (this.offset <= 0) return;
    const out = this.buffer.slice(0, this.offset);
    this.offset = 0;
    this.port.postMessage(out, [out.buffer]);
  }

  process(inputs) {
    if (this.stopped) return false;
    const input = inputs[0]?.[0];
    if (!input || !input.length) return true;
    let pos = 0;
    while (pos < input.length) {
      const take = Math.min(input.length - pos, this.batchSamples - this.offset);
      this.buffer.set(input.subarray(pos, pos + take), this.offset);
      this.offset += take;
      pos += take;
      if (this.offset >= this.batchSamples) this.flush();
    }
    return true;
  }
}

registerProcessor("meeting-recorder-processor", MeetingRecorderProcessor);
