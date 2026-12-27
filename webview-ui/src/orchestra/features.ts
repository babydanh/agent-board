import type { ComponentType } from 'react';

import type { Orchestra, OrchestraEngine, OrchestraJob } from '../../../core/src/orchestra.js';
import type { PanelTarget } from './hooks.js';

/** A part of a feature, loaded the first time the page shows it. */
export type Load<P> = () => Promise<{ default: ComponentType<P> }>;

export interface TitleBarProps {
  /** `null` is "all of them". */
  orchestra: Orchestra | null;
}
/** A field named `engine`, `account` or `machine` goes into the `create` command. */
export interface CreateFormProps {
  engine: OrchestraEngine;
  setFolder: (folder: string) => void;
}
export interface ConductorProps {
  orchestra: Orchestra;
}
export interface JobProps {
  orchestra: Orchestra;
  job: OrchestraJob;
}
/** Rendered inside the message form, before the send button: its buttons are `type="button"`. */
export interface MessageBoxProps {
  orchestra: Orchestra;
  jobId?: string;
  text: string;
  setText: (text: string) => void;
}
export interface AllViewProps {
  orchestras: Orchestra[];
}
/** Open after Ctrl K; the part draws its own window over the page. */
export interface SearchProps {
  onClose: () => void;
  onOpen: (target: PanelTarget) => void;
}

interface Tab<P> {
  label: string;
  load: Load<P>;
}

export interface FeatureSlots {
  titleBar?: Load<TitleBarProps>;
  createForm?: Load<CreateFormProps>;
  /** Beside the folder field. */
  folder?: Load<CreateFormProps>;
  conductorTab?: Tab<ConductorProps>;
  jobTab?: Tab<JobProps>;
  messageBox?: Load<MessageBoxProps>;
  allView?: Load<AllViewProps>;
  search?: Load<SearchProps>;
}

export type FeatureName =
  | 'changes'
  | 'usage'
  | 'engines'
  | 'accounts'
  | 'tools'
  | 'terminal'
  | 'sessions'
  | 'history'
  | 'machines'
  | 'library'
  | 'voice'
  | 'share'
  | 'desktop'
  | 'rules'
  | 'notes'
  | 'habit'
  | 'routines'
  | 'proofs';

/**
 * The registry. A feature lives in `./<name>/` and takes its places here, on its own lines only;
 * one without a place renders nothing.
 */
export const FEATURES: Record<FeatureName, FeatureSlots> = {
  // F1
  changes: { jobTab: { label: 'Thay đổi', load: () => import('./changes/Tab.js') } },

  // F2
  usage: { titleBar: () => import('./usage/TitleBar.js') },

  // F3
  engines: { createForm: () => import('./engines/CreateField.js') },

  // F4
  accounts: {
    createForm: () => import('./accounts/CreateField.js'),
    conductorTab: { label: 'Tài khoản', load: () => import('./accounts/Tab.js') },
  },

  tools: { conductorTab: { label: 'Công cụ', load: () => import('./tools/Tab.js') } },

  // F5
  terminal: {
    conductorTab: { label: 'Terminal', load: () => import('./terminal/TerminalTab.js') },
  },

  // F6
  sessions: { allView: () => import('./sessions/Sessions.js') },

  // F7
  history: { search: () => import('./history/Search.js') },

  // F8
  machines: { conductorTab: { label: 'Cloud', load: () => import('./machines/Tab.js') } },

  // F9
  library: { messageBox: () => import('./library/Commands.js') },

  // F10
  voice: { messageBox: () => import('./voice/VoiceButton.js') },

  // F11
  share: { conductorTab: { label: 'Chia sẻ', load: () => import('./share/ShareTab.js') } },

  rules: { conductorTab: { label: 'Cấm', load: () => import('./rules/Tab.js') } },

  notes: { conductorTab: { label: 'Sổ nhớ', load: () => import('./notes/Tab.js') } },

  habit: { conductorTab: { label: 'Sửa nếp', load: () => import('./habit/Tab.js') } },

  routines: { conductorTab: { label: 'Việc lặp', load: () => import('./routines/Tab.js') } },

  proofs: { jobTab: { label: 'Bằng chứng', load: () => import('./proofs/Tab.js') } },

  // F12
  desktop: {
    folder: () => import('./desktop/Folder.js'),
    messageBox: () => import('./desktop/MessageBox.js'),
    allView: () => import('./desktop/AllView.js'),
  },
};
