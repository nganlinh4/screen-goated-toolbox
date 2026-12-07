import { LocalizedError } from '@/lib/failureText';

export interface TimelineWriteOwner {
  isCurrent: () => boolean;
  onInvalidated: (listener: () => void) => () => void;
  audioFence?: import('@/lib/audioImportWriteFence').AudioImportWriteFence;
}

export class AudioSavedNotPublishedError extends LocalizedError {
  constructor() { super('audioImportEditsUnsaved'); }
}

export class AudioSavedPreviewError extends LocalizedError {
  constructor() { super('audioImportPreviewFailed'); }
}
