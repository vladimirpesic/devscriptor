#import <Foundation/Foundation.h>

int computeTotal(int count);

@protocol Payable <NSObject> // [[interface Payable]]
- (int)pay; // [[function Payable.pay]]
@end

@interface Base : NSObject // [[class Base]]
- (NSString *)describe;
@end

@interface Cart : Base <Payable> // [[class Cart; extends Base; implements Payable]]
+ (Cart *)create;
- (NSString *)checkout;
- (BOOL)validate;
@end
