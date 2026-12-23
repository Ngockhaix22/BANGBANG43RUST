/** Battle level badge: a glass ball in the team colour set in a metal ring. The ring gets richer
 * every five levels; around the player's own ball runs the golden EXP arc. Drawn once per look
 * (m7_robo_world.js keeps the picture), so the gradients cost nothing per frame. */
const TONES = {self: ['#b6ffa6', '#2fb52a', '#0a4a12'], ally: ['#a8ecff', '#1b8be0', '#07306e'], enemy: ['#ffc0b0', '#e23327', '#5e0710']};
/** Light edge, body, dark edge of the metal: bronze, silver, gold, amethyst, and level 20. */
const METALS = [['#ffd9b0', '#b06a35', '#4a2410'], ['#ffffff', '#a9b8cc', '#3d4a5e'], ['#fff6b8', '#f0ac1c', '#7a4300'],
  ['#f6d6ff', '#a44df0', '#3b0f73'], ['#fff3c4', '#ff5a2a', '#7a0d1c']];
export const badgeTier = level => Math.min(4, Math.floor(level / 5));

export function paintLevelBadge(c, size, {level, tone, exp = null}) {
  const s = size / 64, metal = METALS[badgeTier(level)], [light, body, dark] = TONES[tone];
  const disc = (r, fill, y = 31) => { c.beginPath(); c.arc(32, y, r, 0, Math.PI * 2); c.fillStyle = fill; c.fill(); };
  const linear = (y0, y1, stops) => { const g = c.createLinearGradient(20, y0, 44, y1); stops.forEach(([at, color]) => g.addColorStop(at, color)); return g; };
  c.save(); c.scale(s, s);
  if (level >= 15) {   // four studs behind the ring
    c.save(); c.translate(32, 31); c.rotate(Math.PI / 4);
    c.fillStyle = metal[2]; c.fillRect(-23, -23, 46, 46); c.fillStyle = linear(-22, 22, [[0, metal[0]], [.5, metal[1]], [1, metal[2]]]); c.fillRect(-21, -21, 42, 42);
    c.restore();
  }
  c.shadowColor = '#000c'; c.shadowBlur = 4 * s; c.shadowOffsetY = 2 * s; disc(28, '#050b16'); c.shadowColor = '#0000';
  disc(27, linear(4, 58, [[0, metal[0]], [.42, metal[1]], [.6, metal[2]], [.82, metal[1]], [1, metal[0]]]));   // ring
  disc(22.5, linear(8, 54, [[0, metal[2]], [1, metal[0]]]));                                                   // its inner bevel
  disc(20.5, '#050b16');
  if (exp !== null) {
    c.lineWidth = 4.4; c.strokeStyle = '#141b2a'; c.beginPath(); c.arc(32, 31, 22, 0, Math.PI * 2); c.stroke();
    if (exp > 0) {
      c.lineCap = 'round'; c.shadowColor = '#ffb300'; c.shadowBlur = 5 * s; c.strokeStyle = linear(6, 56, [[0, '#fffbd0'], [.5, '#ffd21f'], [1, '#ff9a00']]);
      c.beginPath(); c.arc(32, 31, 22, -Math.PI / 2, -Math.PI / 2 + Math.PI * 2 * Math.min(1, exp)); c.stroke(); c.shadowColor = '#0000';
    }
  }
  const ball = c.createRadialGradient(26, 22, 2, 32, 33, 21);
  ball.addColorStop(0, light); ball.addColorStop(.45, body); ball.addColorStop(1, dark); disc(19.5, ball);
  const rim = c.createRadialGradient(32, 54, 1, 32, 50, 16);   // light coming back from below
  rim.addColorStop(0, `${light}b0`); rim.addColorStop(1, `${light}00`);
  c.save(); c.beginPath(); c.arc(32, 31, 19.5, 0, Math.PI * 2); c.clip(); c.fillStyle = rim; c.fillRect(10, 34, 44, 20); c.restore();
  const text = String(level);
  c.font = `900 ${text.length > 1 ? 25 : 29}px Tahoma, Arial, sans-serif`; c.textAlign = 'center'; c.textBaseline = 'middle'; c.lineJoin = 'round';
  c.lineWidth = text.length > 1 ? 5 : 6; c.strokeStyle = '#040a14'; c.strokeText(text, 32, 33);
  c.fillStyle = level >= 20 ? '#ffe66b' : '#fff'; c.fillText(text, 32, 33);
  const gloss = c.createLinearGradient(0, 13, 0, 30); gloss.addColorStop(0, '#ffffffc0'); gloss.addColorStop(1, '#ffffff08');
  c.fillStyle = gloss; c.beginPath(); c.ellipse(32, 20.5, 13.5, 7.5, 0, 0, Math.PI * 2); c.fill();
  c.restore();
}
