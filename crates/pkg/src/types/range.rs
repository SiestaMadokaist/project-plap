use crate::types::unit::{self, INDEX_FIRST};

#[derive(Debug)]
pub enum RangeError {
    /** upperbound, target */
    Overflow(unit::Index1, unit::Index1),
    /** lowerbound, target */
    Underflow(unit::Index1, unit::Index1),
}

#[derive(Debug, Clone, Copy)]
pub struct RangeSlice {
    from: unit::Index1,
    to: unit::Index1,
}

impl RangeSlice {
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

    pub fn slice<T: Clone>(&self, v: Vec<T>) -> Result<Vec<T>, RangeError> {
        if self.from.lt(&INDEX_FIRST) {
            return Err(RangeError::Underflow(INDEX_FIRST, self.from));
        }
        let l = unit::Index1(v.len() as i32);
        if self.to.gt(&l) {
            return Err(RangeError::Overflow(l, self.to));
        }
        let sliced = &v[self.from.idx()..self.to.idx() + 1];
        Ok(sliced.to_vec())
    }

    fn normalized(&self) -> RangeSlice {
        if self.from.gt(&self.to) {
            RangeSlice {
                from: self.to,
                to: self.from,
            }
        } else {
            *self
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::types::{
        range::{RangeError, RangeSlice},
        unit::{Index1, INDEX_FIRST},
    };

    #[test]
    fn test_front() -> Result<(), RangeError> {
        let original = [1, 2, 3, 4, 5, 6].to_vec();
        let range = RangeSlice::new(Index1(1), Index1(4));
        let sliced = range.slice(original)?;
        assert_eq!(sliced.len(), 4);
        assert_eq!(sliced[0], 1);
        assert_eq!(sliced[1], 2);
        assert_eq!(sliced[2], 3);
        assert_eq!(sliced[3], 4);
        Ok(())
    }

    #[test]
    fn test_end() -> Result<(), RangeError> {
        let original = [1, 2, 3, 4, 5, 6].to_vec();
        let range = RangeSlice::new(Index1(3), Index1(6));
        let sliced = range.slice(original)?;
        assert_eq!(sliced.len(), 4);
        assert_eq!(sliced[0], 3);
        assert_eq!(sliced[1], 4);
        assert_eq!(sliced[2], 5);
        assert_eq!(sliced[3], 6);
        Ok(())
    }

    #[test]
    fn test_mid() -> Result<(), RangeError> {
        let original = [1, 2, 3, 4, 5, 6].to_vec();
        let range = RangeSlice::new(Index1(3), Index1(4));
        let sliced = range.slice(original)?;
        assert_eq!(sliced.len(), 2);
        assert_eq!(sliced[0], 3);
        assert_eq!(sliced[1], 4);
        Ok(())
    }

    #[test]
    fn test_full() -> Result<(), RangeError> {
        let original = [1, 2, 3, 4, 5, 6].to_vec();
        let range = RangeSlice::new(Index1(1), Index1(6));
        let sliced = range.slice(original)?;
        assert_eq!(sliced.len(), 6);
        assert_eq!(sliced[0], 1);
        assert_eq!(sliced[1], 2);
        assert_eq!(sliced[2], 3);
        assert_eq!(sliced[3], 4);
        Ok(())
    }

    #[test]
    fn test_low() -> Result<(), RangeError> {
        let original = [1, 2, 3, 4, 5, 6].to_vec();
        let range = RangeSlice::new(Index1(-3), Index1(2));
        let sliced = range.slice(original);
        assert!(sliced.is_err());
        if let Err(RangeError::Underflow(lb, t)) = sliced {
            assert_eq!(lb, INDEX_FIRST);
            assert_eq!(t, Index1(-3));
        } else {
            panic!("should not reach here");
        }
        Ok(())
    }

    #[test]
    fn test_high() -> Result<(), RangeError> {
        let original = [1, 2, 3, 4, 5, 6].to_vec();
        let range = RangeSlice::new(Index1(4), Index1(7));
        let sliced = range.slice(original);
        assert!(sliced.is_err());
        if let Err(RangeError::Overflow(ub, t)) = sliced {
            assert_eq!(ub, Index1(6));
            assert_eq!(t, Index1(7));
        } else {
            panic!("should not reach here");
        }
        Ok(())
    }
}
