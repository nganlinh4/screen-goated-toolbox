import * as THREE from "three";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { QUAD_WIREFRAME_MARKER } from "./segmented-geometry";
import type { ViewerMaterialSet } from "./viewer-materials";

const MAX_MODEL_ASSET_BYTES = 100 * 1024 * 1024;
const MIN_MODEL_ASSET_BYTES = 20;

/// Fetches and parses a model preview, refusing any asset outside the size
/// bounds before it reaches the glTF parser.
export async function loadModelAsset(dataUrl: string, signal: AbortSignal): Promise<THREE.Group> {
  const response = await fetch(dataUrl, { cache: "no-store", signal });
  if (!response.ok) throw new Error("Model preview was unavailable");
  const declared = Number(response.headers.get("content-length") || 0);
  if (
    declared !== 0
    && (!Number.isSafeInteger(declared) || declared < MIN_MODEL_ASSET_BYTES || declared > MAX_MODEL_ASSET_BYTES)
  ) {
    throw new Error("Model preview exceeded its size limit");
  }
  const bytes = await response.arrayBuffer();
  if (bytes.byteLength < MIN_MODEL_ASSET_BYTES || bytes.byteLength > MAX_MODEL_ASSET_BYTES) {
    throw new Error("Model preview exceeded its size limit");
  }
  if (signal.aborted) throw new Error("Model preview was superseded");
  const asset = await new GLTFLoader().parseAsync(bytes, "");
  asset.scene.animations = asset.animations;
  return asset.scene;
}

/// The runtime marks the primitive holding the source file's face loops.
/// Rendering those instead of a triangle wireframe is what makes a quad read
/// as one face, matching the mesh the download actually contains. The returned
/// edges start hidden and fully transparent; the viewer fades them in.
export function adoptQuadEdges(object: THREE.Object3D): THREE.LineSegments[] {
  const edges: THREE.LineSegments[] = [];
  object.traverse((child) => {
    if (!(child instanceof THREE.LineSegments)) return;
    if (child.userData?.[QUAD_WIREFRAME_MARKER] !== true) return;
    const replacement = new THREE.LineBasicMaterial({
      color: 0x12161a,
      transparent: true,
      opacity: 0,
      depthTest: true,
    });
    const previous = Array.isArray(child.material) ? child.material : [child.material];
    previous.forEach((material) => material.dispose());
    child.material = replacement;
    child.renderOrder = 2;
    child.visible = false;
    edges.push(child);
  });
  return edges;
}

/// Releases every GPU resource an object tree owns: geometry, each viewer
/// material variant, their textures and skeletons. `shared` is never disposed
/// because other trees keep using it.
export function disposeObjectTree(root: THREE.Object3D, shared?: THREE.Texture) {
  const disposed = new Set<THREE.Material>();
  const disposedTextures = new Set<THREE.Texture>();
  const disposedSkeletons = new Set<THREE.Skeleton>();
  root.traverse((child) => {
    if (child instanceof THREE.SkinnedMesh && !disposedSkeletons.has(child.skeleton)) {
      disposedSkeletons.add(child.skeleton);
      child.skeleton.dispose();
    }
    if (!(child instanceof THREE.Mesh || child instanceof THREE.Points
      || child instanceof THREE.LineSegments)) return;
    child.geometry?.dispose();
    const set = child.userData.viewerMaterials as ViewerMaterialSet | undefined;
    const materials = set
      ? [set.original, set.toon, set.parts].flatMap((entry) => Array.isArray(entry) ? entry : [entry])
      : (Array.isArray(child.material) ? child.material : [child.material]);
    materials.forEach((material) => {
      if (disposed.has(material)) return;
      disposed.add(material);
      Object.values(material).forEach((value) => {
        if (value instanceof THREE.Texture && value !== shared && !disposedTextures.has(value)) {
          disposedTextures.add(value);
          value.dispose();
        }
      });
      material.dispose();
    });
  });
}
