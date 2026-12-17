//! Exact port of CPython `heapq` (heappush/heappop/heapify) so the pending-event array has the
//! same layout as `BattleArena.pending` (bots scan it in array order).

/// Ordering key (Python tuple comparison of the heap entries).
pub trait Keyed {
    fn key(&self) -> (i64, u64);
}

fn lt<T: PartialOrd>(a: &T, b: &T) -> bool {
    a < b
}

fn siftdown<T: PartialOrd>(heap: &mut [T], start: usize, mut pos: usize) {
    while pos > start {
        let parent = (pos - 1) >> 1;
        if lt(&heap[pos], &heap[parent]) {
            heap.swap(pos, parent);
            pos = parent;
            continue;
        }
        break;
    }
}

fn siftup<T: PartialOrd>(heap: &mut [T], mut pos: usize) {
    let end = heap.len();
    let start = pos;
    let mut child = 2 * pos + 1;
    while child < end {
        let right = child + 1;
        if right < end && !lt(&heap[child], &heap[right]) {
            child = right;
        }
        heap.swap(pos, child);
        pos = child;
        child = 2 * pos + 1;
    }
    siftdown(heap, start, pos);
}

pub fn heappush<T: PartialOrd>(heap: &mut Vec<T>, item: T) {
    heap.push(item);
    let n = heap.len() - 1;
    siftdown(heap, 0, n);
}

pub fn heappop<T: PartialOrd>(heap: &mut Vec<T>) -> Option<T> {
    let last = heap.pop()?;
    if heap.is_empty() {
        return Some(last);
    }
    let ret = std::mem::replace(&mut heap[0], last);
    siftup(heap, 0);
    Some(ret)
}

pub fn heapify<T: PartialOrd>(heap: &mut [T]) {
    let n = heap.len();
    for i in (0..n / 2).rev() {
        siftup(heap, i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_python_layout() {
        // python: h=[]; [heapq.heappush(h,(d,i)) for i,d in enumerate([5,3,8,1,9,2],1)]; heapq.heappop(h); h
        let mut h: Vec<(i64, u64)> = Vec::new();
        for (i, d) in [5, 3, 8, 1, 9, 2].iter().enumerate() {
            heappush(&mut h, (*d, i as u64 + 1));
        }
        assert_eq!(heappop(&mut h), Some((1, 4)));
        assert_eq!(h, vec![(2, 6), (3, 2), (8, 3), (5, 1), (9, 5)]);
    }
}
