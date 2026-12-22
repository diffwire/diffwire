import { formatNote, type Job } from "./note-format";

self.onmessage = ({ data }: MessageEvent<Job>) =>
  formatNote(data, (reply) => self.postMessage(reply));
