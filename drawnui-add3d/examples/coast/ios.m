#import <Foundation/Foundation.h>
#import <UIKit/UIKit.h>
static __weak UIScreen *attached;
int tuning_mobile(void){
 UIUserInterfaceIdiom i=UIDevice.currentDevice.userInterfaceIdiom;
 if (@available(iOS 14.0,*)) if(NSProcessInfo.processInfo.isiOSAppOnMac)return 0;
 return i==UIUserInterfaceIdiomPhone || i==UIUserInterfaceIdiomPad;
}
int tuning_max(void){
 UIScreen *s=attached;
 if(!s)for(UIScene *scene in UIApplication.sharedApplication.connectedScenes){
   if([scene isKindOfClass:UIWindowScene.class] && scene.activationState==UISceneActivationStateForegroundActive){s=((UIWindowScene*)scene).screen;break;}
 }
 return (int)(s ?: UIScreen.mainScreen).maximumFramesPerSecond;
}
