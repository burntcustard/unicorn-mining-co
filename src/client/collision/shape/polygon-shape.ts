import * as Vec from '../../utilities/vector';
import { AABBValue } from '../axis-aligned-bounds';
import { TransformValue } from '../../utilities/vector-math';
import { linearSlop } from '../../../specs/physics';
import { Shape } from './base';

export const hasCollisionArea = (points: number[][]) =>
  Math.abs(
    points.reduce((area, [x, y], index) => {
      const next = points[(index + 1) % points.length];

      return area + x * next[1] - next[0] * y;
    }, 0),
  ) > 0.1;

const temp = Vec.create();

/**
 * A convex polygon. It is assumed that the interior of the polygon is to the
 * left of each edge.
 */
export class PolygonShape extends Shape {
  m_centroid: Vec.Value;
  m_normals: Vec.Value[];
  declare m_radius: number;
  declare m_type: 'polygon';
  static TYPE = 'polygon' as const;

  /**
   * Create a convex hull from at least three local points.
   *
   * Warning: the points may be re-ordered, even if they form a convex polygon
   * Collinear points are reduced to the farthest endpoint, allowing for
   * floating-point error in rotated model geometry.
   */
  _set(vertices: Vec.Value[], slop = linearSlop): void {
    if (vertices.length < 3) {
      this._setAsBox(100, 100);
      return;
    }

    let n = vertices.length;

    // Perform welding and copy vertices into local buffer.
    const ps: Vec.Value[] = [];

    for (let i = 0; i < n; ++i) {
      const v = vertices[i];

      let unique = true;

      for (let j = 0; j < ps.length; ++j) {
        if (Vec.distanceSquared(v, ps[j]) < 0.25 * (slop * slop)) {
          unique = false;
          break;
        }
      }

      if (unique) {
        ps.push(Vec.clone(v));
      }
    }

    // Folding polygons can be thinner than the weld distance. Keep their real
    // hull when welding alone would turn them into a degenerate polygon.
    const fallback = () => {
      if (ps.length < vertices.length && slop > Number.EPSILON) {
        this._set(vertices, Number.EPSILON);
      } else {
        this._setAsBox(100, 100);
      }
    };

    n = ps.length;

    if (n < 3) {
      // Polygon is degenerate.
      fallback();
      return;
    }

    // Create the convex hull using the Gift wrapping algorithm
    // http://en.wikipedia.org/wiki/Gift_wrapping_algorithm

    // Find the right most point on the hull (in case of multiple points bottom most is used)
    let i0 = 0;
    let x0 = ps[0].x;

    for (let i = 1; i < n; ++i) {
      const x = ps[i].x;

      if (x > x0 || (x === x0 && ps[i].y < ps[i0].y)) {
        i0 = i;
        x0 = x;
      }
    }

    const hull: number[] = [];
    let m = 0;
    let ih = i0;

    for (;;) {
      hull[m] = ih;

      let ie = 0;
      const origin = ps[ih];

      for (let j = 1; j < n; ++j) {
        if (ie === ih) {
          ie = j;
          continue;
        }

        const rx = ps[ie].x - origin.x;
        const ry = ps[ie].y - origin.y;
        const vx = ps[j].x - origin.x;
        const vy = ps[j].y - origin.y;
        const cross = rx * vy - ry * vx;
        const distance = rx * rx + ry * ry;
        const candidateDistance = vx * vx + vy * vy;
        const tolerance = 1e-12 * (distance + candidateDistance);

        // Rotation leaves tiny cross products between collinear model points.
        // Keep the farthest endpoint instead of wrapping into an interior cycle.
        if (cross < -tolerance) {
          ie = j;
        }

        if (Math.abs(cross) <= tolerance && candidateDistance > distance) {
          ie = j;
        }
      }

      ++m;
      ih = ie;

      if (ie === i0) {
        break;
      }

      if (m === n) {
        fallback();
        return;
      }
    }

    if (m < 3) {
      // Polygon is degenerate.
      fallback();
      return;
    }

    this.m_count = m;

    this.m_vertices = hull.map((index) => ps[index]);

    // Compute normals. Ensure the edges have non-zero length.
    this.m_normals = this.m_vertices.map((vertex, index) => {
      const next = this.m_vertices[(index + 1) % m];
      const normal = Vec.create(next.y - vertex.y, vertex.x - next.x);

      Vec.normalize(normal, normal);
      return normal;
    });

    // Compute the polygon centroid.
    this.m_centroid = computeCentroid(this.m_vertices, m);
  }

  /**
   * Fallback shape for degenerate input.
   */
  _setAsBox(hx: number, hy: number): void {
    // start with right-bottom, counter-clockwise, as in Gift wrapping algorithm in PolygonShape._set()
    this.m_vertices = [
      Vec.create(hx, -hy),
      Vec.create(hx, hy),
      Vec.create(-hx, hy),
      Vec.create(-hx, -hy),
    ];
    this.m_normals = [
      Vec.create(1, 0),
      Vec.create(0, 1),
      Vec.create(-1, 0),
      Vec.create(0, -1),
    ];
    Vec.setXY(this.m_centroid, 0, 0);
    this.m_count = 4;
  }

  /**
   * Given a transform, compute the associated axis aligned bounding box for a
   * shape.
   *
   * @param aabb Returns the axis aligned box.
   * @param xf The world transform of the shape.
   */
  computeAABB(aabb: AABBValue, xf: TransformValue): void {
    let minX = Infinity;
    let minY = Infinity;
    let maxX = -Infinity;
    let maxY = -Infinity;

    for (let i = 0; i < this.m_count; ++i) {
      const v = this.m_vertices[i];
      const x = xf.q.cos * v.x - xf.q.sin * v.y + xf.p.x;
      const y = xf.q.sin * v.x + xf.q.cos * v.y + xf.p.y;

      minX = Math.min(minX, x);
      maxX = Math.max(maxX, x);
      minY = Math.min(minY, y);
      maxY = Math.max(maxY, y);
    }

    Vec.setXY(aabb.lowerBound, minX - this.m_radius, minY - this.m_radius);
    Vec.setXY(aabb.upperBound, maxX + this.m_radius, maxY + this.m_radius);
  }

  constructor(vertices: Vec.Value[], collisionMargin?: number) {
    super();

    this.m_type = PolygonShape.TYPE;
    this.m_radius = collisionMargin ?? 2 * linearSlop;
    this.m_centroid = Vec.create();
    this.m_vertices = [];
    this.m_normals = [];
    this.m_count = 0;

    if (vertices.length) {
      this._set(vertices);
    }
  }
}

function computeCentroid(vs: Vec.Value[], count: number): Vec.Value {
  const c = Vec.create();
  let area = 0;

  // pRef is the reference point for forming triangles.
  // It's location doesn't change the result (except for rounding error).
  const pRef = Vec.create();

  const inv3 = 1 / 3;

  for (let i = 0; i < count; ++i) {
    // Triangle vertices.
    const p1 = pRef;
    const p2 = vs[i];
    const p3 = i + 1 < count ? vs[i + 1] : vs[0];

    const D = Vec.cross(p2, p3);

    const triangleArea = 0.5 * D;

    area += triangleArea;

    // Area weighted centroid
    Vec.combine3Into(temp, 1, p1, 1, p2, 1, p3);
    Vec.addScaled(c, temp, triangleArea * inv3, c);
  }

  // Centroid
  Vec.scale(c, 1 / area, c);
  return c;
}

export { PolygonShape as Polygon };
