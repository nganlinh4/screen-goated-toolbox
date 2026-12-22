/** Only complete media may replace stored assets or acknowledge a recording. */
export async function downloadProjectMedia(url: string): Promise<Blob> {
  const response = await fetch(url);
  if (!response.ok || response.status === 206) {
    throw new Error(`Media download did not return a complete file (HTTP ${response.status})`);
  }
  const blob = await response.blob();
  if (!blob.size) throw new Error("Media download returned an empty file");
  return blob;
}
