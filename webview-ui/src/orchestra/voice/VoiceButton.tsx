import './voice.css';

import type { MessageBoxProps } from '../features.js';
import { MicView } from './MicView.js';
import { useMic } from './useMic.js';
import { appended } from './write.js';

/** The microphone of the message box: the words are added to the text, not sent. */
export default function VoiceButton({ text, setText }: MessageBoxProps) {
  // `useMic` calls the newest of these: the words arrive later, when the text may have changed.
  const mic = useMic((words) => setText(appended(text, words)));
  return (
    <MicView
      state={mic.state}
      note={mic.note}
      onPress={mic.press}
      onAgree={mic.agree}
      onCancel={mic.cancel}
    />
  );
}
