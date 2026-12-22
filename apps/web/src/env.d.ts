/// <reference types="@rsbuild/core/types" />

declare module "*.svg" {
  const src: string;
  export default src;
}

// The optional features of this bundle (rsbuild.config.ts). A lazy import behind one of these is
// dropped from a build without the feature.
declare const BUILD_MEMORY: boolean;
declare const BUILD_RETRIEVAL: boolean;
/** Needs `BUILD_RETRIEVAL`. */
declare const BUILD_RAG: boolean;
declare const BUILD_SPECIALISTS: boolean;
declare const BUILD_PLUGINS: boolean;
