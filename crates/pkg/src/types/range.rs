use crate::types::unit::{self, INDEX_FIRST};

pub enum RangeError {
    /** upperbound, target */
    Overflow(unit::Index1, unit::Index1),
    /** lowerbound, target */
    Underflow(unit::Index1, unit::Index1),
}

#[derive(Debug, Clone, Copy)]
pub struct Range {
    from: unit::Index1,
    to: unit::Index1,
}

impl Range {
    pub fn new(a: unit::Index1, b: unit::Index1) -> Self {
        let x = Self { from: a, to: b };
        x.normalized()
    }

    pub fn can_slice(&self, size: &unit::Index1) -> Result<bool, RangeError> {
        if self.from.lt(&INDEX_FIRST) {
            return Err(RangeError::Underflow(INDEX_FIRST, self.from));
        }
        if self.to.gt(size) {
            return Err(RangeError::Overflow(*size, self.to));
        }
        Ok(true)
    }

    pub fn from(&self) -> unit::Index1 {
        self.from
    }

    pub fn to(&self) -> unit::Index1 {
        self.to
    }

    // pub fn slice<T>(&self, v: Vec<T>) -> Result<&[T], RangeError> {
    //     if self.from.lt(&INDEX_FIRST) {
    //         return Err(RangeError::Underflow(INDEX_FIRST, self.from));
    //     }
    //     let l: unit::Index1 = unit::Index0(v.len() as i32).into();
    //     if self.to.gt(&l) {
    //         return Err(RangeError::Overflow(l, self.to));
    //     }
    //     let sliced = &v[self.from.idx()..self.to.idx()];
    //     Ok(sliced)
    // }

    fn normalized(&self) -> Range {
        if self.from.gt(&self.to) {
            Range {
                from: self.to,
                to: self.from,
            }
        } else {
            *self
        }
    }
}
