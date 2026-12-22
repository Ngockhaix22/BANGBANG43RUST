// One entry point for skins that recolour native skill/buff/bullet effects.
// Each skin's swap only fires for its own externalId, so chaining them is safe.
import {sasukeFxResource} from './sasuke/skin.js';
import {trieuVanFxResource} from './trieuvan/skin.js';
export function skinFxResource(resource, external) {
  return trieuVanFxResource(sasukeFxResource(resource, external), external);
}
