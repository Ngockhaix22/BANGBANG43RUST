// Sinh bằng tools/buff_icons/build_buff_icons.py - đừng sửa tay.
// Icon thật cho các buff mà bảng gốc để ảnh trống hoặc ảnh thay thế.
const ROOT = '/rez/zh_CN/icon/';
const ICONS = '__ICONS__'.split(' ');
const read = packed => new Map(packed.split(' ').map(row => row.split(':').map(Number)));
const FIXED = read('__FIXED__');
const PLAIN = read('__PLAIN__');
const HIDDEN = new Set('__HIDDEN__'.split(' ').map(Number));
const at = index => ({url: ROOT + ICONS[index], width: 32, height: 32});
const drawable = asset => !!asset?.url && asset.status !== 'missing' && asset.exists !== false
  && !/offline_empty_buff|\.swf$/.test(asset.url) && !(Number(asset.width) <= 1);

/** Buff kỹ thuật không có gì để người chơi xem: không chiếm ô trên thanh buff. */
export function buffIconHidden(templateId) { return HIDDEN.has(Number(templateId)); }

/** Icon luôn vẽ được cho một buff đang hiện trên thanh. */
export function buffIcon(templateId, resource) {
  const id = Number(templateId);
  if (FIXED.has(id)) return at(FIXED.get(id));
  if (drawable(resource)) return resource;
  return at(PLAIN.get(id) ?? __DEFAULT__);
}
